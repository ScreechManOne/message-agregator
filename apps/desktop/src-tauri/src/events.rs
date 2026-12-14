//! Forwards core events to the interface and turns them into tray counters and system
//! notifications.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::Timelike;
use most_core::api::{CoreApi, CoreEvent};
use most_types::{ConversationFilter, ConversationId, MessageBody, ServiceKind};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;
use tauri_specta::Event;
use tokio::sync::broadcast::error::RecvError;

use crate::notify_rules::{Incoming, NotifySettings, decide};
use crate::settings::SettingsStore;
use crate::tray;

/// Event delivered to every window of the interface; the payload is the core event itself.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct CoreEventMsg(pub CoreEvent);

/// Text of a message for the notification body.
pub fn preview_text(body: &MessageBody) -> String {
    match body {
        MessageBody::Text { text } | MessageBody::Notice { text, .. } => text.clone(),
        MessageBody::Email { subject, .. } => subject.clone(),
        MessageBody::Image { caption, .. } | MessageBody::File { caption, .. } => {
            caption.clone().unwrap_or_else(|| "Вложение".to_owned())
        }
        MessageBody::Video { caption, kind, .. } => caption.clone().unwrap_or_else(|| {
            match kind {
                most_types::VideoKind::Video => "Видео",
                most_types::VideoKind::Round => "Видеосообщение",
                most_types::VideoKind::Gif => "GIF",
            }
            .to_owned()
        }),
        MessageBody::Audio {
            attachment,
            caption,
        } => caption.clone().unwrap_or_else(|| attachment.name.clone()),
        MessageBody::Voice { .. } => "Голосовое сообщение".to_owned(),
    }
}

/// Cuts a notification body to `max` characters.
pub fn shorten(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max).collect();
    format!("{cut}…")
}

#[derive(Default)]
struct ConversationCache {
    known: HashMap<ConversationId, (ServiceKind, String)>,
}

impl ConversationCache {
    async fn refresh(&mut self, core: &dyn CoreApi) {
        if let Ok(list) = core.list_conversations(ConversationFilter::default()).await {
            for c in list {
                self.known.insert(c.id, (c.service, c.title));
            }
        }
    }
}

fn minute_of_day() -> u16 {
    let now = chrono::Local::now();
    (now.hour() * 60 + now.minute()) as u16
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}

/// Starts the task that listens to the core for the lifetime of the app.
pub fn spawn(app: AppHandle, core: Arc<dyn CoreApi>) {
    tauri::async_runtime::spawn(async move {
        let mut rx = core.subscribe();
        let mut cache = ConversationCache::default();
        cache.refresh(core.as_ref()).await;
        loop {
            let event = match rx.recv().await {
                Ok(event) => event,
                Err(RecvError::Lagged(_)) => {
                    cache.refresh(core.as_ref()).await;
                    continue;
                }
                Err(RecvError::Closed) => break,
            };
            let _ = CoreEventMsg(event.clone()).emit(&app);
            match event {
                CoreEvent::UnreadTotalChanged { total } => tray::update_unread(&app, total),
                CoreEvent::ConversationUpdated { conversation } => {
                    cache
                        .known
                        .insert(conversation.id, (conversation.service, conversation.title));
                }
                CoreEvent::MessageReceived { message } => {
                    if !cache.known.contains_key(&message.conversation) {
                        cache.refresh(core.as_ref()).await;
                    }
                    let settings = settings_of(&app);
                    let known = cache.known.get(&message.conversation);
                    let incoming = Incoming {
                        service: known.map(|(service, _)| service),
                        contact: message.sender.contact.as_ref().map(|c| c.as_str()),
                        external_id: &message.sender.external_id,
                        is_self: message.sender.is_self,
                    };
                    if decide(&settings, &incoming, minute_of_day()).is_ok() {
                        let title = known
                            .map(|(_, title)| title.as_str())
                            .unwrap_or(&message.sender.display_name);
                        let body = if settings.show_preview {
                            format!(
                                "{}: {}",
                                message.sender.display_name,
                                shorten(&preview_text(&message.body), 120)
                            )
                        } else {
                            "Новое сообщение".to_owned()
                        };
                        notify(&app, title, &body);
                    }
                }
                CoreEvent::IncomingCallNotice { caller, .. } => {
                    let settings = settings_of(&app);
                    if settings.enabled {
                        notify(&app, "Входящий звонок", &caller.display_name);
                    }
                }
                _ => {}
            }
        }
    });
}

fn settings_of(app: &AppHandle) -> NotifySettings {
    app.state::<SettingsStore>().get().notifications
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorten_flattens_and_cuts() {
        assert_eq!(shorten("a  b\nc", 10), "a b c");
        assert_eq!(shorten("абвгде", 3), "абв…");
    }

    #[test]
    fn preview_of_text_and_voice() {
        assert_eq!(preview_text(&MessageBody::Text { text: "hi".into() }), "hi");
    }
}
