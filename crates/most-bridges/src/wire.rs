//! JSON shapes of the bridgev2 provisioning API and their translation to Most types.
//!
//! Only the documented HTTP contract is modelled here. No mautrix code is used.

use std::collections::BTreeMap;

use serde::Deserialize;

use most_connector::{DisplayKind, Field, FieldKind, LoginStep};
use most_types::{ConnectionState, ImportedContact};

/// One login flow as listed by `GET /login/flows`.
#[derive(Debug, Clone, Deserialize)]
pub struct WireFlow {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// Response of `GET /login/flows`.
#[derive(Debug, Clone, Deserialize)]
pub struct WireFlows {
    #[serde(default)]
    pub flows: Vec<WireFlow>,
}

/// One input field of a `user_input` step.
#[derive(Debug, Clone, Deserialize)]
pub struct WireField {
    #[serde(rename = "type", default)]
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// bridgev2 marks fields the user may leave empty.
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireUserInput {
    #[serde(default)]
    pub fields: Vec<WireField>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireCookies {
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireDisplay {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub data: String,
}

/// The logged in account inside a `complete` step or a `whoami` answer.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireProfile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub email: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireUserLogin {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub profile: WireProfile,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireComplete {
    #[serde(default)]
    pub user_login_id: String,
    #[serde(default)]
    pub user_login: Option<WireUserLogin>,
}

/// One step returned by `login/start` and `login/step`.
#[derive(Debug, Clone, Deserialize)]
pub struct WireStep {
    #[serde(default)]
    pub login_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub step_id: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub user_input: Option<WireUserInput>,
    #[serde(default)]
    pub cookies: Option<WireCookies>,
    #[serde(default)]
    pub display_and_wait: Option<WireDisplay>,
    #[serde(default)]
    pub complete: Option<WireComplete>,
}

/// Bridge state of one login (`bridge_state` event, also embedded in `whoami`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireState {
    #[serde(default)]
    pub state_event: String,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WireLogin {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub state: WireState,
}

/// Response of `GET /whoami`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireWhoami {
    #[serde(default)]
    pub logins: Vec<WireLogin>,
}

/// One entry of `GET /contacts`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireContact {
    /// Id of the user in the remote network.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Phone numbers, usernames and other handles, for example `tel:+79991234567`.
    #[serde(default)]
    pub identifiers: Vec<String>,
    /// The bridge ghost that stands for this contact on the Matrix side.
    #[serde(default)]
    pub mxid: String,
    /// Existing direct chat with the contact, if any.
    #[serde(default)]
    pub dm_room_mxid: String,
}

/// Response of `GET /contacts`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireContacts {
    #[serde(default)]
    pub contacts: Vec<WireContact>,
}

/// Error body of the bridge: `{"errcode": "...", "error": "..."}`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WireError {
    #[serde(default)]
    pub errcode: String,
    #[serde(default)]
    pub error: String,
}

/// What the connector must remember about a step to answer it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRef {
    /// Bridge step id.
    pub step_id: String,
    /// Bridge step type, used in the URL of the answer.
    pub step_type: String,
}

/// Result of translating a bridge step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Translated {
    /// A step that the user must see or answer.
    Step(LoginStep, StepRef),
    /// The login finished. Carries the bridge login id and a label for the account.
    Complete {
        /// Bridge `user_login_id`.
        login_id: String,
        /// Human readable label: name, username, phone or the id.
        label: String,
    },
}

/// Why a step could not be translated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TranslateError {
    /// The step type is not one of the four bridgev2 types.
    #[error("unsupported bridge step type: {0}")]
    UnknownType(String),
    /// The step type is known but its payload is missing.
    #[error("bridge step {0} has no payload")]
    MissingPayload(String),
}

/// Maps a bridgev2 field type to the widget kind of the wizard.
pub fn field_kind(bridge_type: &str) -> FieldKind {
    match bridge_type {
        "phone_number" => FieldKind::Phone,
        "email" => FieldKind::Email,
        "password" | "token" => FieldKind::Password,
        "2fa_code" => FieldKind::Code,
        // username, url, domain, select and anything new are shown as plain text.
        _ => FieldKind::Text,
    }
}

/// Translates one bridgev2 login step into the universal [`LoginStep`].
pub fn translate_step(step: &WireStep) -> Result<Translated, TranslateError> {
    let step_ref = || StepRef {
        step_id: step.step_id.clone(),
        step_type: step.kind.clone(),
    };
    match step.kind.as_str() {
        "user_input" => {
            let input = step
                .user_input
                .as_ref()
                .ok_or_else(|| TranslateError::MissingPayload(step.kind.clone()))?;
            let fields = input
                .fields
                .iter()
                .map(|f| Field {
                    id: f.id.clone(),
                    label: if f.name.is_empty() {
                        f.id.clone()
                    } else {
                        f.name.clone()
                    },
                    kind: field_kind(&f.kind),
                    required: !f.optional,
                })
                .collect();
            Ok(Translated::Step(
                LoginStep::UserInput { fields },
                step_ref(),
            ))
        }
        "cookies" => {
            let cookies = step
                .cookies
                .as_ref()
                .ok_or_else(|| TranslateError::MissingPayload(step.kind.clone()))?;
            Ok(Translated::Step(
                LoginStep::WebLogin {
                    url: cookies.url.clone(),
                },
                step_ref(),
            ))
        }
        "display_and_wait" => {
            let display = step
                .display_and_wait
                .as_ref()
                .ok_or_else(|| TranslateError::MissingPayload(step.kind.clone()))?;
            let (kind, data) = match display.kind.as_str() {
                "qr" => (DisplayKind::Qr, display.data.clone()),
                // "code", "emoji" and "nothing" are all shown as text. For "nothing" the
                // instructions are the only thing to show.
                "nothing" => (DisplayKind::Code, step.instructions.clone()),
                _ => (DisplayKind::Code, display.data.clone()),
            };
            Ok(Translated::Step(
                LoginStep::DisplayAndWait { kind, data },
                step_ref(),
            ))
        }
        "complete" => {
            let complete = step
                .complete
                .as_ref()
                .ok_or_else(|| TranslateError::MissingPayload(step.kind.clone()))?;
            let login = complete.user_login.clone().unwrap_or_default();
            let login_id = if complete.user_login_id.is_empty() {
                login.id.clone()
            } else {
                complete.user_login_id.clone()
            };
            let label = [
                &login.name,
                &login.profile.name,
                &login.profile.username,
                &login.profile.phone,
                &login.profile.email,
                &login_id,
            ]
            .into_iter()
            .find(|s| !s.is_empty())
            .cloned()
            .unwrap_or_default();
            Ok(Translated::Complete { login_id, label })
        }
        other => Err(TranslateError::UnknownType(other.to_owned())),
    }
}

/// Turns a bridge contact into an [`ImportedContact`]. Entries without any id are dropped.
///
/// Identifiers look like `tel:+79991234567` or `telegram:username` (a `scheme:value` pair).
pub fn imported_contact(c: &WireContact) -> Option<ImportedContact> {
    if c.id.is_empty() {
        return None;
    }
    let mut phone = None;
    let mut username = None;
    for ident in &c.identifiers {
        let (scheme, value) = ident.split_once(':').unwrap_or(("", ident));
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        if scheme == "tel" {
            phone.get_or_insert_with(|| value.to_owned());
        } else {
            username.get_or_insert_with(|| value.trim_start_matches('@').to_owned());
        }
    }
    let display_name = if c.name.trim().is_empty() {
        phone
            .clone()
            .or_else(|| username.clone())
            .unwrap_or_else(|| c.id.clone())
    } else {
        c.name.trim().to_owned()
    };
    Some(ImportedContact {
        external_id: c.id.clone(),
        display_name,
        phone,
        username,
    })
}

/// Maps a bridge state event to the standard [`ConnectionState`].
///
/// `LOGGED_OUT` maps to `BadCredentials`: the session is gone and the user must log in again.
pub fn connection_state(state_event: &str) -> ConnectionState {
    match state_event {
        "CONNECTED" => ConnectionState::Connected,
        "STARTING" | "CONNECTING" => ConnectionState::Connecting,
        "BACKFILLING" => ConnectionState::Backfilling,
        "TRANSIENT_DISCONNECT" => ConnectionState::TransientDisconnect,
        "BAD_CREDENTIALS" | "LOGGED_OUT" => ConnectionState::BadCredentials,
        _ => ConnectionState::UnknownError,
    }
}

/// Body for a `cookies` step: the cookie values the shell extracted from the login page.
pub fn cookies_body(input: &BTreeMap<String, String>) -> serde_json::Value {
    serde_json::to_value(input).unwrap_or_default()
}
