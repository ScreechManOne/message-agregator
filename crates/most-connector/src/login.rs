//! Universal login steps used by the connection wizard.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;

use most_types::ConnectedAccount;

macro_rules! string_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Type)]
        pub struct $name(pub String);

        impl $name {
            /// Wraps any string-like value.
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }
    };
}

string_id! {
    /// Identifier of a login flow of one connector, for example `qr` or `phone`.
    FlowId
}
string_id! {
    /// Identifier of a login in progress, issued by [`Connector::start_login`](crate::Connector::start_login).
    LoginId
}

/// Answer of the user to a [`LoginStep::UserInput`]: field id to value.
pub type LoginInput = BTreeMap<String, String>;

/// A way to log in to a service, offered to the user in the wizard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct LoginFlow {
    /// Flow identifier.
    pub id: FlowId,
    /// Short name, for example "QR code".
    pub name: String,
    /// One-line explanation.
    pub description: String,
}

/// Kind of value a field expects, used to pick an input widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    /// Free text.
    Text,
    /// Email address.
    Email,
    /// Phone number.
    Phone,
    /// One-time code.
    Code,
    /// Secret that must be masked.
    Password,
}

/// One input field of a [`LoginStep::UserInput`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Field {
    /// Key under which the value is returned in [`LoginInput`].
    pub id: String,
    /// Label to display.
    pub label: String,
    /// Input widget kind.
    pub kind: FieldKind,
    /// Whether the value must not be empty.
    pub required: bool,
}

/// What to display while waiting for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DisplayKind {
    /// `data` is the content of a QR code to render.
    Qr,
    /// `data` is a short code the user must type in another app.
    Code,
}

/// One universal step of a login flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LoginStep {
    /// Ask the user to fill in fields (phone, code, app password...).
    UserInput {
        /// Fields to show.
        fields: Vec<Field>,
    },
    /// Open the service's own web login page.
    WebLogin {
        /// Address to open.
        url: String,
    },
    /// Show a QR code or a code and wait until the user acts in another app.
    DisplayAndWait {
        /// What `data` is.
        kind: DisplayKind,
        /// Content to display.
        data: String,
    },
    /// Login finished.
    Complete {
        /// The new account.
        account: ConnectedAccount,
    },
}

/// Result of starting a login: its id and the first step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct LoginSession {
    /// Identifier to pass to `submit_step`.
    pub login: LoginId,
    /// First step to show.
    pub step: LoginStep,
}
