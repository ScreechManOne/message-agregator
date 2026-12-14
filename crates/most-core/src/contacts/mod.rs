//! Contacts merged from identities in different services (package 6).
//!
//! [`ContactBook`] keeps the people the user talks to. Every appearance of a person in a
//! service is an [`Identity`]; identities that look like the same person are proposed for
//! merging ([`ContactBook::suggest_merges`]) and merged by hand ([`ContactBook::merge`]).
//! Merging never loses an identity, and [`ContactBook::split`] undoes it.

use std::collections::{BTreeMap, BTreeSet};

use most_types::{
    AccountId, Contact, ContactId, Identity, ImportedContact, MergeSuggestion, ServiceKind,
};
use serde::{Deserialize, Serialize};

/// Errors of contact operations.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContactError {
    /// No such contact.
    #[error("contact {0} not found")]
    NotFound(ContactId),
    /// A contact cannot be merged with itself.
    #[error("cannot merge a contact with itself")]
    SameContact,
    /// The contact has no such identity.
    #[error("the contact has no such identity")]
    NoSuchIdentity,
    /// The contact has only one identity, so there is nothing to split off.
    #[error("the contact has a single identity")]
    SingleIdentity,
}

/// Storable state of a [`ContactBook`], so the shell can persist it between runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ContactBookState {
    contacts: Vec<Contact>,
    /// Ids that were absorbed by a merge and where they point now.
    redirects: BTreeMap<ContactId, ContactId>,
    /// Pairs the user said are different people.
    keep_apart: BTreeSet<(ContactId, ContactId)>,
    next_seq: u64,
}

/// What [`ContactBook::import`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// New contacts.
    pub added: usize,
    /// Existing contacts that received a missing name or handle.
    pub updated: usize,
}

/// The set of known contacts with merge logic.
#[derive(Debug, Clone, Default)]
pub struct ContactBook {
    state: ContactBookState,
}

fn pair(a: &ContactId, b: &ContactId) -> (ContactId, ContactId) {
    if a <= b {
        (a.clone(), b.clone())
    } else {
        (b.clone(), a.clone())
    }
}

fn same_identity(a: &Identity, b: &Identity) -> bool {
    a.service == b.service && a.account == b.account && a.external_id == b.external_id
}

/// Normalizes a phone number: digits only, Russian `8…` becomes `7…`, `+` is dropped.
/// Returns `None` when the text does not look like a phone number.
pub fn normalize_phone(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if !(10..=15).contains(&digits.len()) {
        return None;
    }
    if digits.len() == 11 && digits.starts_with('8') {
        return Some(format!("7{}", &digits[1..]));
    }
    if digits.len() == 10 && digits.starts_with('9') {
        return Some(format!("7{digits}"));
    }
    Some(digits)
}

/// Normalizes an email address for comparison. `None` when it is not an address.
pub fn normalize_email(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_lowercase();
    let (local, domain) = trimmed.split_once('@')?;
    if local.is_empty() || !domain.contains('.') {
        return None;
    }
    Some(trimmed)
}

/// Normalizes a person's name: case, `ё`, punctuation and word order do not matter.
/// Returns `None` for names with fewer than two words, which are too ambiguous to compare.
pub fn normalize_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'ё' => 'е',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    let mut words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    words.sort_unstable();
    Some(words.join(" "))
}

impl ContactBook {
    /// Creates an empty book.
    pub fn new() -> Self {
        Self::default()
    }

    /// Restores a book saved with [`state`](Self::state).
    pub fn from_state(state: ContactBookState) -> Self {
        Self { state }
    }

    /// State to persist.
    pub fn state(&self) -> &ContactBookState {
        &self.state
    }

    /// All contacts, ordered by name.
    pub fn list(&self) -> Vec<Contact> {
        let mut all = self.state.contacts.clone();
        all.sort_by(|a, b| {
            a.display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        all
    }

    /// Follows merges: the id a contact has now, even if it was absorbed into another one.
    pub fn resolve(&self, id: &ContactId) -> ContactId {
        let mut current = id;
        // Chains are short; the bound only protects against corrupted state.
        for _ in 0..self.state.redirects.len() + 1 {
            match self.state.redirects.get(current) {
                Some(next) => current = next,
                None => break,
            }
        }
        current.clone()
    }

    /// Returns a contact by id, following merges.
    pub fn get(&self, id: &ContactId) -> Option<&Contact> {
        let id = self.resolve(id);
        self.state.contacts.iter().find(|c| c.id == id)
    }

    /// Finds the contact that owns an identity.
    pub fn find_by_identity(&self, identity: &Identity) -> Option<&Contact> {
        self.state
            .contacts
            .iter()
            .find(|c| c.identities.iter().any(|i| same_identity(i, identity)))
    }

    /// Registers an identity seen in a message or a roster. Returns the owning contact:
    /// the existing one for a known identity, otherwise a new contact.
    pub fn observe(&mut self, display_name: &str, identity: Identity) -> ContactId {
        if let Some(existing) = self.find_by_identity(&identity) {
            return existing.id.clone();
        }
        let id = self.fresh_id();
        self.state.contacts.push(Contact {
            id: id.clone(),
            display_name: display_name.to_owned(),
            avatar: None,
            identities: vec![identity],
        });
        id
    }

    /// Adds the contact list a service gave for one account (WhatsApp address book, Telegram
    /// contacts). Known identities are kept and only get what they lacked: a handle, and a
    /// name when the stored one was just the raw id. Contacts the user merged or renamed are
    /// never overwritten, so running the import again is safe.
    pub fn import(
        &mut self,
        service: ServiceKind,
        account: &AccountId,
        imported: &[ImportedContact],
    ) -> ImportReport {
        let mut report = ImportReport::default();
        for item in imported {
            if item.external_id.is_empty() {
                continue;
            }
            let handle = item.phone.clone().or_else(|| item.username.clone());
            let identity = Identity {
                service,
                account: account.clone(),
                external_id: item.external_id.clone(),
                handle: handle.clone(),
            };
            let Some(contact) = self
                .state
                .contacts
                .iter_mut()
                .find(|c| c.identities.iter().any(|i| same_identity(i, &identity)))
            else {
                self.observe(&item.display_name, identity);
                report.added += 1;
                continue;
            };
            let mut changed = false;
            if let Some(ident) = contact
                .identities
                .iter_mut()
                .find(|i| same_identity(i, &identity))
                && ident.handle.is_none()
                && handle.is_some()
            {
                ident.handle = handle;
                changed = true;
            }
            let unnamed =
                contact.display_name == item.external_id || contact.display_name.trim().is_empty();
            if unnamed && contact.identities.len() == 1 && contact.display_name != item.display_name
            {
                contact.display_name = item.display_name.clone();
                changed = true;
            }
            if changed {
                report.updated += 1;
            }
        }
        report
    }

    fn fresh_id(&mut self) -> ContactId {
        loop {
            self.state.next_seq += 1;
            let id = ContactId::new(format!("contact-{}", self.state.next_seq));
            if !self.state.contacts.iter().any(|c| c.id == id)
                && !self.state.redirects.contains_key(&id)
            {
                return id;
            }
        }
    }

    /// Proposes merges, best first: same phone, same email, then same name.
    /// Pairs the user rejected or already merged are not proposed again.
    pub fn suggest_merges(&self) -> Vec<MergeSuggestion> {
        let mut best: BTreeMap<(ContactId, ContactId), (f32, &'static str)> = BTreeMap::new();
        let mut note = |a: &ContactId, b: &ContactId, confidence: f32, reason: &'static str| {
            if a == b {
                return;
            }
            let key = pair(a, b);
            if self.state.keep_apart.contains(&key) {
                return;
            }
            let slot = best.entry(key).or_insert((0.0, reason));
            if confidence > slot.0 {
                *slot = (confidence, reason);
            }
        };

        let mut by_phone: BTreeMap<String, Vec<&ContactId>> = BTreeMap::new();
        let mut by_email: BTreeMap<String, Vec<&ContactId>> = BTreeMap::new();
        let mut by_name: BTreeMap<String, Vec<&ContactId>> = BTreeMap::new();
        for c in &self.state.contacts {
            if let Some(n) = normalize_name(&c.display_name) {
                by_name.entry(n).or_default().push(&c.id);
            }
            for i in &c.identities {
                if let Some(h) = &i.handle {
                    if let Some(e) = normalize_email(h) {
                        by_email.entry(e).or_default().push(&c.id);
                    } else if let Some(p) = normalize_phone(h) {
                        by_phone.entry(p).or_default().push(&c.id);
                    }
                }
            }
        }
        for (groups, confidence, reason) in [
            (by_phone, 0.95, "same phone number"),
            (by_email, 0.95, "same email address"),
            (by_name, 0.6, "same name"),
        ] {
            for ids in groups.values() {
                for (n, a) in ids.iter().enumerate() {
                    for b in &ids[n + 1..] {
                        note(a, b, confidence, reason);
                    }
                }
            }
        }
        let mut out: Vec<MergeSuggestion> = best
            .into_iter()
            .map(|((first, second), (confidence, reason))| MergeSuggestion {
                first,
                second,
                reason: reason.to_owned(),
                confidence,
            })
            .collect();
        out.sort_by(|a, b| {
            b.confidence
                .total_cmp(&a.confidence)
                .then_with(|| a.first.cmp(&b.first))
                .then_with(|| a.second.cmp(&b.second))
        });
        out
    }

    /// Merges `second` into `first`. The result keeps the id and name of `first` and the
    /// union of all identities; the id of `second` keeps resolving to the result.
    pub fn merge(
        &mut self,
        first: &ContactId,
        second: &ContactId,
    ) -> Result<Contact, ContactError> {
        let first = self.resolve(first);
        let second = self.resolve(second);
        if first == second {
            return Err(ContactError::SameContact);
        }
        let first_pos = self.position(&first)?;
        let second_pos = self.position(&second)?;
        let absorbed = self.state.contacts.remove(second_pos);
        let first_pos = if second_pos < first_pos {
            first_pos - 1
        } else {
            first_pos
        };
        let target = &mut self.state.contacts[first_pos];
        for identity in absorbed.identities {
            if !target
                .identities
                .iter()
                .any(|i| same_identity(i, &identity))
            {
                target.identities.push(identity);
            }
        }
        if target.avatar.is_none() {
            target.avatar = absorbed.avatar;
        }
        let merged = target.clone();
        self.state
            .redirects
            .insert(absorbed.id.clone(), first.clone());
        // Redirect everything that already pointed at the absorbed contact.
        for to in self.state.redirects.values_mut() {
            if *to == absorbed.id {
                *to = first.clone();
            }
        }
        self.state.keep_apart = std::mem::take(&mut self.state.keep_apart)
            .into_iter()
            .filter_map(|(a, b)| {
                let a = if a == absorbed.id { first.clone() } else { a };
                let b = if b == absorbed.id { first.clone() } else { b };
                (a != b).then(|| pair(&a, &b))
            })
            .collect();
        Ok(merged)
    }

    /// Detaches one identity from a merged contact into a contact of its own and remembers
    /// that the two are different people. Returns `(remaining, detached)`.
    pub fn split(
        &mut self,
        contact: &ContactId,
        identity: &Identity,
    ) -> Result<(Contact, Contact), ContactError> {
        let id = self.resolve(contact);
        let pos = self.position(&id)?;
        let source = &mut self.state.contacts[pos];
        let idx = source
            .identities
            .iter()
            .position(|i| same_identity(i, identity))
            .ok_or(ContactError::NoSuchIdentity)?;
        if source.identities.len() < 2 {
            return Err(ContactError::SingleIdentity);
        }
        let detached_identity = source.identities.remove(idx);
        let remaining = source.clone();
        let new_id = self.fresh_id();
        let name = detached_identity
            .handle
            .clone()
            .unwrap_or_else(|| detached_identity.external_id.clone());
        let detached = Contact {
            id: new_id.clone(),
            display_name: name,
            avatar: None,
            identities: vec![detached_identity],
        };
        self.state.contacts.push(detached.clone());
        self.state.keep_apart.insert(pair(&id, &new_id));
        Ok((remaining, detached))
    }

    /// Records that two contacts are different people, so they are not suggested again.
    pub fn dismiss_suggestion(&mut self, first: &ContactId, second: &ContactId) {
        let (a, b) = (self.resolve(first), self.resolve(second));
        if a != b {
            self.state.keep_apart.insert(pair(&a, &b));
        }
    }

    /// Renames a contact.
    pub fn rename(&mut self, id: &ContactId, name: &str) -> Result<(), ContactError> {
        let id = self.resolve(id);
        let pos = self.position(&id)?;
        self.state.contacts[pos].display_name = name.to_owned();
        Ok(())
    }

    fn position(&self, id: &ContactId) -> Result<usize, ContactError> {
        self.state
            .contacts
            .iter()
            .position(|c| &c.id == id)
            .ok_or_else(|| ContactError::NotFound(id.clone()))
    }
}

#[cfg(test)]
mod tests;
