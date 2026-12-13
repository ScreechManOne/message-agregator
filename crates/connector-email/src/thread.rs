//! Grouping of messages into conversations by `Message-ID`, `In-Reply-To` and `References`.

use std::collections::HashMap;

use crate::parse::ParsedEmail;

/// 128-bit FNV-1a hash as 32 hex digits. Unlike `DefaultHasher` it never changes between
/// Rust versions, so ids derived from it survive upgrades.
pub fn stable_hash(input: &str) -> String {
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013B;
    let mut h: u128 = 0x6C62_272E_07BB_0142_62B8_2175_6295_C58D;
    for b in input.bytes() {
        h ^= u128::from(b);
        h = h.wrapping_mul(PRIME);
    }
    format!("{h:032x}")
}

/// Remembers which thread each seen message id belongs to.
///
/// The root id of a thread is the oldest known id of its chain: the first entry of
/// `References`, else `In-Reply-To`, else the message's own id. When a message links two
/// threads that were separate so far (a reply arrived before its parent), the earlier index
/// entries keep resolving to their old root, so a rebuilt index after a restart should be
/// fed oldest message first.
#[derive(Debug, Default, Clone)]
pub struct ThreadIndex {
    roots: HashMap<String, String>,
}

impl ThreadIndex {
    /// Creates an empty index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the id under which `mail` is known: its own id, or a stable synthetic one when
    /// the message has no `Message-ID`.
    pub fn own_id(mail: &ParsedEmail) -> String {
        match &mail.message_id {
            Some(id) => id.clone(),
            None => {
                let from = mail.from.as_ref().map_or("", |f| f.address.as_str());
                let key = format!(
                    "{}\0{:?}\0{from}\0{}",
                    mail.subject, mail.date_ms, mail.text
                );
                format!("noid-{}", stable_hash(&key))
            }
        }
    }

    /// Finds or creates the thread of `mail` and returns its root id.
    pub fn assign(&mut self, mail: &ParsedEmail) -> String {
        let own = Self::own_id(mail);
        let chain: Vec<&String> = mail.references.iter().chain(&mail.in_reply_to).collect();

        let root = chain
            .iter()
            .find_map(|id| self.roots.get(*id).cloned())
            .or_else(|| self.roots.get(&own).cloned())
            .or_else(|| chain.first().map(|id| (*id).clone()))
            .unwrap_or_else(|| own.clone());

        for id in chain {
            self.roots.entry(id.clone()).or_insert_with(|| root.clone());
        }
        self.roots.insert(own, root.clone());
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(id: &str, in_reply_to: &[&str], references: &[&str]) -> ParsedEmail {
        ParsedEmail {
            message_id: Some(id.into()),
            in_reply_to: in_reply_to.iter().map(|s| s.to_string()).collect(),
            references: references.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn standalone_message_is_its_own_root() {
        let mut idx = ThreadIndex::new();
        assert_eq!(idx.assign(&mail("a", &[], &[])), "a");
    }

    #[test]
    fn replies_join_the_thread() {
        let mut idx = ThreadIndex::new();
        let root = idx.assign(&mail("a", &[], &[]));
        assert_eq!(idx.assign(&mail("b", &["a"], &["a"])), root);
        assert_eq!(idx.assign(&mail("c", &["b"], &["a", "b"])), root);
    }

    #[test]
    fn reply_without_references_uses_in_reply_to() {
        let mut idx = ThreadIndex::new();
        let root = idx.assign(&mail("a", &[], &[]));
        assert_eq!(idx.assign(&mail("b", &["a"], &[])), root);
    }

    #[test]
    fn reply_before_parent_still_groups() {
        let mut idx = ThreadIndex::new();
        let r1 = idx.assign(&mail("c", &["b"], &["a", "b"]));
        assert_eq!(r1, "a");
        assert_eq!(idx.assign(&mail("a", &[], &[])), "a");
        assert_eq!(idx.assign(&mail("b", &["a"], &["a"])), "a");
    }

    #[test]
    fn stable_hash_is_stable() {
        assert_eq!(stable_hash(""), "6c62272e07bb014262b821756295c58d");
        assert_ne!(stable_hash("a"), stable_hash("b"));
    }

    #[test]
    fn unrelated_messages_stay_apart() {
        let mut idx = ThreadIndex::new();
        let a = idx.assign(&mail("a", &[], &[]));
        let b = idx.assign(&mail("b", &[], &[]));
        assert_ne!(a, b);
    }

    #[test]
    fn missing_message_id_gets_stable_synthetic_id() {
        let m = ParsedEmail {
            subject: "hi".into(),
            ..Default::default()
        };
        assert_eq!(ThreadIndex::own_id(&m), ThreadIndex::own_id(&m));
        assert!(ThreadIndex::own_id(&m).starts_with("noid-"));
    }
}
