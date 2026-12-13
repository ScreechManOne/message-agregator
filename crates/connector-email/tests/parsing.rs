//! Parsing tests on fixture messages.

use connector_email::parse::parse;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn cyrillic_headers_and_body() {
    let m = parse(&fixture("cyrillic.eml")).unwrap();
    assert_eq!(m.subject, "Привет, мир");
    let from = m.from.unwrap();
    assert_eq!(from.name.as_deref(), Some("Анна Смирнова"));
    assert_eq!(from.address, "anna@example.org");
    assert_eq!(m.text.trim(), "Привет! Как дела?");
    assert_eq!(m.message_id.as_deref(), Some("m1@example.org"));
    // 2026-03-10 12:00:00 +0300 = 09:00:00 UTC
    assert_eq!(m.date_ms, Some(1_773_133_200_000));
}

#[test]
fn reply_chain_headers() {
    let m = parse(&fixture("reply.eml")).unwrap();
    assert_eq!(m.in_reply_to, vec!["m1@example.org"]);
    assert_eq!(m.references, vec!["root@example.org", "m1@example.org"]);
    assert_eq!(m.to.len(), 2);
    assert_eq!(m.to[0].name.as_deref(), Some("Anna"));
    assert_eq!(m.to[1].address, "carol@example.org");
    assert_eq!(m.cc[0].address, "dave@example.org");
}

#[test]
fn html_and_attachment() {
    let m = parse(&fixture("html_attachment.eml")).unwrap();
    assert_eq!(m.text.trim(), "Invoice attached.");
    assert!(m.html.as_deref().unwrap().contains("<b>attached</b>"));
    assert_eq!(m.attachments.len(), 1);
    let a = &m.attachments[0];
    assert_eq!(a.name, "invoice.pdf");
    assert_eq!(a.mime, "application/pdf");
    assert_eq!(a.data, b"%PDF-1.4\n");
}

#[test]
fn html_only_message_gets_text() {
    let m = parse(&fixture("html_only.eml")).unwrap();
    assert!(m.html.is_some());
    assert!(m.text.contains("Hello"));
    assert!(!m.text.contains("<p>"));
}

#[test]
fn garbage_does_not_panic() {
    let _ = parse(b"");
    let _ = parse(b"\xff\xfe\x00 not a mail");
}
