//! Parsing of raw RFC 5322 messages into [`ParsedEmail`].

use mail_parser::{Address, HeaderValue, MessageParser, MimeHeaders};
use most_types::EmailAddress;

/// An attachment with its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAttachment {
    /// File name, a placeholder when the message has none.
    pub name: String,
    /// MIME type.
    pub mime: String,
    /// Content.
    pub data: Vec<u8>,
}

/// A message after parsing, independent of IMAP.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedEmail {
    /// `Message-ID` without angle brackets.
    pub message_id: Option<String>,
    /// `In-Reply-To` ids without angle brackets.
    pub in_reply_to: Vec<String>,
    /// `References` ids, oldest first.
    pub references: Vec<String>,
    /// Decoded subject, empty when absent.
    pub subject: String,
    /// First `From` address.
    pub from: Option<EmailAddress>,
    /// `To` addresses.
    pub to: Vec<EmailAddress>,
    /// `Cc` addresses.
    pub cc: Vec<EmailAddress>,
    /// `Date` as Unix milliseconds.
    pub date_ms: Option<i64>,
    /// Plain-text body. Made from the HTML part when the message has no text part.
    pub text: String,
    /// HTML body, kept for the "show as email" view. Must be sanitized before rendering.
    pub html: Option<String>,
    /// Attachments (inline images included).
    pub attachments: Vec<ParsedAttachment>,
}

/// Parse failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the message is not valid RFC 5322")]
pub struct ParseError;

fn clean_id(id: &str) -> String {
    id.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .to_owned()
}

fn id_list(value: &HeaderValue<'_>) -> Vec<String> {
    match value {
        HeaderValue::Text(t) => t
            .split_whitespace()
            .map(clean_id)
            .filter(|s| !s.is_empty())
            .collect(),
        HeaderValue::TextList(list) => list
            .iter()
            .flat_map(|t| t.split_whitespace())
            .map(clean_id)
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn addresses(addr: Option<&Address<'_>>) -> Vec<EmailAddress> {
    let Some(addr) = addr else {
        return Vec::new();
    };
    addr.iter()
        .filter_map(|a| {
            let address = a.address.as_ref()?.trim().to_owned();
            (!address.is_empty()).then(|| EmailAddress {
                address,
                name: a
                    .name
                    .as_ref()
                    .map(|n| n.trim().to_owned())
                    .filter(|n| !n.is_empty()),
            })
        })
        .collect()
}

/// Parses a raw message. Broken encodings are decoded leniently; only input that is not a
/// message at all fails.
pub fn parse(raw: &[u8]) -> Result<ParsedEmail, ParseError> {
    let msg = MessageParser::default().parse(raw).ok_or(ParseError)?;

    let html = msg.body_html(0).map(|h| h.into_owned());
    let text = msg.body_text(0).map(|t| t.into_owned()).unwrap_or_default();

    let attachments = msg
        .attachments()
        .enumerate()
        .map(|(i, part)| ParsedAttachment {
            name: part
                .attachment_name()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("attachment-{}", i + 1)),
            mime: part
                .content_type()
                .map(|ct| match ct.subtype() {
                    Some(sub) => format!("{}/{}", ct.ctype(), sub),
                    None => ct.ctype().to_owned(),
                })
                .unwrap_or_else(|| "application/octet-stream".into()),
            data: part.contents().to_vec(),
        })
        .collect();

    let from = addresses(msg.from()).into_iter().next();

    Ok(ParsedEmail {
        message_id: msg.message_id().map(clean_id).filter(|s| !s.is_empty()),
        in_reply_to: id_list(msg.in_reply_to()),
        references: id_list(msg.references()),
        subject: msg.subject().unwrap_or_default().trim().to_owned(),
        from,
        to: addresses(msg.to()),
        cc: addresses(msg.cc()),
        date_ms: msg.date().map(|d| d.to_timestamp() * 1000),
        text,
        html,
        attachments,
    })
}
