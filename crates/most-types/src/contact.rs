//! Contacts merged from identities in different services.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{AccountId, ContactId, MediaId, ServiceKind};

/// One appearance of a person in one service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Identity {
    /// Service of the identity.
    pub service: ServiceKind,
    /// Account through which the identity was seen.
    pub account: AccountId,
    /// Identifier inside the service.
    pub external_id: String,
    /// Human-facing handle: phone, username or email address.
    pub handle: Option<String>,
}

/// A person, possibly merged from several identities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Contact {
    /// Contact identifier.
    pub id: ContactId,
    /// Name to display.
    pub display_name: String,
    /// Avatar media handle.
    pub avatar: Option<MediaId>,
    /// Known identities.
    pub identities: Vec<Identity>,
}

/// Proposal to merge two contacts that look like the same person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct MergeSuggestion {
    /// First contact.
    pub first: ContactId,
    /// Second contact.
    pub second: ContactId,
    /// Why the core thinks they match, for example "same phone number".
    pub reason: String,
    /// Confidence from 0.0 to 1.0.
    pub confidence: f32,
}

/// A contact pulled from a messenger's own contact list (phone book, saved contacts).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ImportedContact {
    /// Identifier of the user inside the service.
    pub external_id: String,
    /// Name as saved in the service.
    pub display_name: String,
    /// Phone number as given by the service, if known.
    pub phone: Option<String>,
    /// Username or other handle, if known.
    pub username: Option<String>,
}
