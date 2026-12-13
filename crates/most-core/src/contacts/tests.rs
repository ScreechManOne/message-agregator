use most_types::{AccountId, ServiceKind};

use super::*;

fn ident(service: ServiceKind, external: &str, handle: Option<&str>) -> Identity {
    Identity {
        service,
        account: AccountId::new("acc"),
        external_id: external.into(),
        handle: handle.map(Into::into),
    }
}

fn identity_count(book: &ContactBook) -> usize {
    book.list().iter().map(|c| c.identities.len()).sum()
}

#[test]
fn normalizers() {
    assert_eq!(
        normalize_phone("+7 (912) 345-67-89").as_deref(),
        Some("79123456789")
    );
    assert_eq!(
        normalize_phone("8 912 345 67 89").as_deref(),
        Some("79123456789")
    );
    assert_eq!(
        normalize_phone("9123456789").as_deref(),
        Some("79123456789")
    );
    assert_eq!(normalize_phone("12345"), None);
    assert_eq!(
        normalize_email(" Anna@Example.ORG ").as_deref(),
        Some("anna@example.org")
    );
    assert_eq!(normalize_email("anna"), None);
    assert_eq!(
        normalize_name("Пётр  Иванов"),
        normalize_name("иванов, Петр")
    );
    assert_eq!(normalize_name("Anna"), None);
}

#[test]
fn observing_a_known_identity_returns_the_same_contact() {
    let mut book = ContactBook::new();
    let a = book.observe("Anna", ident(ServiceKind::Telegram, "tg1", None));
    let b = book.observe("Anna K.", ident(ServiceKind::Telegram, "tg1", None));
    let c = book.observe("Anna", ident(ServiceKind::Telegram, "tg2", None));
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(book.list().len(), 2);
}

#[test]
fn suggests_by_phone_email_and_name() {
    let mut book = ContactBook::new();
    let tg = book.observe(
        "Аня",
        ident(ServiceKind::Telegram, "t1", Some("+7 912 345 67 89")),
    );
    let wa = book.observe(
        "Anna W",
        ident(ServiceKind::WhatsApp, "w1", Some("89123456789")),
    );
    let mail = book.observe(
        "anna",
        ident(ServiceKind::Email, "e1", Some("Anna@Example.org")),
    );
    let mail2 = book.observe(
        "Anna",
        ident(ServiceKind::Slack, "s1", Some("anna@example.org")),
    );
    let p1 = book.observe("Пётр Иванов", ident(ServiceKind::Discord, "d1", None));
    let p2 = book.observe("Иванов Петр", ident(ServiceKind::Vk, "v1", None));
    let _other = book.observe("Борис", ident(ServiceKind::Discord, "d2", None));

    let s = book.suggest_merges();
    let find = |a: &ContactId, b: &ContactId| {
        s.iter()
            .find(|m| (&m.first == a && &m.second == b) || (&m.first == b && &m.second == a))
    };
    assert_eq!(find(&tg, &wa).unwrap().reason, "same phone number");
    assert_eq!(find(&mail, &mail2).unwrap().reason, "same email address");
    assert_eq!(find(&p1, &p2).unwrap().reason, "same name");
    assert!(find(&tg, &mail).is_none());
    assert_eq!(s.len(), 3);
    // Strong matches come before name matches.
    assert!(s[0].confidence >= s[2].confidence);
}

#[test]
fn merge_keeps_every_identity_and_old_ids_resolve() {
    let mut book = ContactBook::new();
    let a = book.observe("Anna", ident(ServiceKind::Telegram, "t1", None));
    let b = book.observe("Anna", ident(ServiceKind::Email, "e1", Some("a@x.org")));
    let c = book.observe("Anna", ident(ServiceKind::Slack, "s1", None));
    assert_eq!(identity_count(&book), 3);

    let merged = book.merge(&a, &b).unwrap();
    assert_eq!(merged.id, a);
    assert_eq!(merged.identities.len(), 2);
    assert_eq!(book.resolve(&b), a);
    assert_eq!(book.get(&b).unwrap().id, a);

    // Merge into an already absorbed id: it resolves to the survivor.
    let again = book.merge(&c, &b).unwrap();
    assert_eq!(again.id, c);
    assert_eq!(again.identities.len(), 3);
    assert_eq!(book.resolve(&a), c);
    assert_eq!(book.resolve(&b), c);
    assert_eq!(book.list().len(), 1);
    assert_eq!(identity_count(&book), 3);
}

#[test]
fn merge_errors() {
    let mut book = ContactBook::new();
    let a = book.observe("Anna", ident(ServiceKind::Telegram, "t1", None));
    assert_eq!(book.merge(&a, &a), Err(ContactError::SameContact));
    assert!(matches!(
        book.merge(&a, &ContactId::new("nope")),
        Err(ContactError::NotFound(_))
    ));
}

#[test]
fn merging_duplicate_identities_does_not_duplicate() {
    let mut book = ContactBook::new();
    let a = book.observe("Anna", ident(ServiceKind::Telegram, "t1", None));
    let b = book.observe("Anna 2", ident(ServiceKind::Telegram, "t2", None));
    // Corrupt on purpose: give b a copy of a's identity.
    let dup = ident(ServiceKind::Telegram, "t1", None);
    let mut state = book.state().clone();
    state
        .contacts
        .iter_mut()
        .find(|c| c.id == b)
        .unwrap()
        .identities
        .push(dup);
    let mut book = ContactBook::from_state(state);
    let merged = book.merge(&a, &b).unwrap();
    assert_eq!(merged.identities.len(), 2);
}

#[test]
fn split_restores_and_stops_suggesting() {
    let mut book = ContactBook::new();
    let a = book.observe(
        "Anna",
        ident(ServiceKind::Telegram, "t1", Some("+79123456789")),
    );
    let b = book.observe(
        "Anna",
        ident(ServiceKind::WhatsApp, "w1", Some("89123456789")),
    );
    book.merge(&a, &b).unwrap();
    assert!(book.suggest_merges().is_empty());

    let wa = ident(ServiceKind::WhatsApp, "w1", None);
    let (rest, detached) = book.split(&a, &wa).unwrap();
    assert_eq!(rest.identities.len(), 1);
    assert_eq!(detached.identities.len(), 1);
    assert_eq!(identity_count(&book), 2);
    // Same phone, but the user said they are different people.
    assert!(book.suggest_merges().is_empty());
    assert_eq!(book.split(&a, &wa), Err(ContactError::NoSuchIdentity));
    assert_eq!(
        book.split(&a, &ident(ServiceKind::Telegram, "t1", None)),
        Err(ContactError::SingleIdentity)
    );
}

#[test]
fn dismissed_pairs_are_not_suggested() {
    let mut book = ContactBook::new();
    let a = book.observe(
        "Anna B",
        ident(ServiceKind::Telegram, "t1", Some("a@x.org")),
    );
    let b = book.observe("Anna C", ident(ServiceKind::Email, "e1", Some("a@x.org")));
    assert_eq!(book.suggest_merges().len(), 1);
    book.dismiss_suggestion(&b, &a);
    assert!(book.suggest_merges().is_empty());
}

#[test]
fn state_roundtrips_through_json() {
    let mut book = ContactBook::new();
    let a = book.observe("Anna", ident(ServiceKind::Telegram, "t1", None));
    let b = book.observe("Anna", ident(ServiceKind::Email, "e1", None));
    book.merge(&a, &b).unwrap();
    let json = serde_json::to_string(book.state()).unwrap();
    let restored = ContactBook::from_state(serde_json::from_str(&json).unwrap());
    assert_eq!(restored.list(), book.list());
    assert_eq!(restored.resolve(&b), a);
}

#[test]
fn rename_follows_merges() {
    let mut book = ContactBook::new();
    let a = book.observe("Anna", ident(ServiceKind::Telegram, "t1", None));
    let b = book.observe("Anya", ident(ServiceKind::Email, "e1", None));
    book.merge(&a, &b).unwrap();
    book.rename(&b, "Анна Каренина").unwrap();
    assert_eq!(book.get(&a).unwrap().display_name, "Анна Каренина");
}
