//! Sending mail through SMTP.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use lettre::message::header::{ContentType, InReplyTo, References};
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::Tls;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use most_types::EmailAddress;

use crate::config::{Auth, MailboxConfig, Security};
use crate::error::MailError;

/// One file to attach.
#[derive(Debug, Clone)]
pub struct OutFile {
    /// File name shown to the recipient.
    pub name: String,
    /// MIME type.
    pub mime: String,
    /// Content.
    pub data: Vec<u8>,
}

/// Everything needed to build one outgoing email.
#[derive(Debug, Clone, Default)]
pub struct OutMail {
    /// Recipients.
    pub to: Vec<EmailAddress>,
    /// Carbon copy.
    pub cc: Vec<EmailAddress>,
    /// Subject.
    pub subject: String,
    /// Plain text body.
    pub text: String,
    /// Optional HTML alternative.
    pub html: Option<String>,
    /// `Message-ID` of the mail being answered, without brackets.
    pub in_reply_to: Option<String>,
    /// Ids of the whole chain so far, oldest first, without brackets.
    pub references: Vec<String>,
    /// Attachments.
    pub files: Vec<OutFile>,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Generates a unique `Message-ID` (without brackets) for the domain of `address`.
pub fn new_message_id(address: &str) -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let domain = address.rsplit_once('@').map_or("localhost", |(_, d)| d);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut h = RandomState::new().build_hasher();
    h.write_u128(now);
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    format!("{now:x}.{:016x}@{domain}", h.finish())
}

fn mailbox(addr: &EmailAddress) -> Result<Mailbox, MailError> {
    let parsed = addr
        .address
        .parse()
        .map_err(|_| MailError::InvalidInput(format!("bad address: {}", addr.address)))?;
    Ok(Mailbox::new(addr.name.clone(), parsed))
}

/// Builds the RFC 5322 message. Returns it with the `Message-ID` it carries.
pub fn build(cfg: &MailboxConfig, mail: &OutMail) -> Result<(Message, String), MailError> {
    if mail.to.is_empty() {
        return Err(MailError::InvalidInput("no recipients".into()));
    }
    let id = new_message_id(&cfg.address);
    let from = mailbox(&EmailAddress {
        address: cfg.address.clone(),
        name: cfg.display_name.clone(),
    })?;
    let mut b = Message::builder()
        .from(from)
        .subject(mail.subject.clone())
        .message_id(Some(format!("<{id}>")));
    for to in &mail.to {
        b = b.to(mailbox(to)?);
    }
    for cc in &mail.cc {
        b = b.cc(mailbox(cc)?);
    }
    if let Some(irt) = &mail.in_reply_to {
        b = b.header(InReplyTo::from(format!("<{irt}>")));
        let mut refs: Vec<String> = mail.references.iter().map(|r| format!("<{r}>")).collect();
        if !mail.references.contains(irt) {
            refs.push(format!("<{irt}>"));
        }
        b = b.header(References::from(refs.join(" ")));
    }

    let body = match &mail.html {
        Some(html) => MultiPart::alternative()
            .singlepart(SinglePart::plain(mail.text.clone()))
            .singlepart(SinglePart::html(html.clone())),
        None => MultiPart::mixed().singlepart(SinglePart::plain(mail.text.clone())),
    };
    let message = if mail.files.is_empty() {
        match &mail.html {
            Some(_) => b.multipart(body),
            None => b.header(ContentType::TEXT_PLAIN).body(mail.text.clone()),
        }
    } else {
        let mut mixed = MultiPart::mixed().multipart(match &mail.html {
            Some(_) => body,
            None => MultiPart::alternative().singlepart(SinglePart::plain(mail.text.clone())),
        });
        for f in &mail.files {
            let ct = ContentType::parse(&f.mime)
                .unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("valid"));
            mixed = mixed.singlepart(Attachment::new(f.name.clone()).body(f.data.clone(), ct));
        }
        b.multipart(mixed)
    }
    .map_err(|e| MailError::InvalidInput(e.to_string()))?;
    Ok((message, id))
}

fn transport(cfg: &MailboxConfig) -> Result<AsyncSmtpTransport<Tokio1Executor>, MailError> {
    let s = &cfg.smtp;
    let builder = match s.security {
        Security::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&s.host),
        Security::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&s.host),
        Security::Plain => {
            Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&s.host).tls(Tls::None))
        }
    }
    .map_err(|e| MailError::Network(e.to_string()))?;
    let (user, secret, mechanisms) = match &cfg.auth {
        Auth::Password { user, password } => (
            user.clone(),
            password.expose().to_owned(),
            vec![Mechanism::Plain, Mechanism::Login],
        ),
        Auth::XOAuth2 { user, access_token } => (
            user.clone(),
            access_token.expose().to_owned(),
            vec![Mechanism::Xoauth2],
        ),
    };
    Ok(builder
        .port(s.port)
        .credentials(Credentials::new(user, secret))
        .authentication(mechanisms)
        .timeout(Some(Duration::from_secs(30)))
        .build())
}

fn map_smtp(e: lettre::transport::smtp::Error) -> MailError {
    if e.is_permanent()
        && e.status()
            .is_some_and(|c| c.to_string().starts_with("53") || c.to_string() == "454")
    {
        return MailError::BadCredentials;
    }
    MailError::Network(e.to_string())
}

/// Sends the message. Returns the `Message-ID` of the sent mail.
pub async fn send(cfg: &MailboxConfig, mail: &OutMail) -> Result<String, MailError> {
    let (message, id) = build(cfg, mail)?;
    transport(cfg)?.send(message).await.map_err(map_smtp)?;
    Ok(id)
}

/// Checks that the SMTP server accepts the credentials, without sending anything.
pub async fn check(cfg: &MailboxConfig) -> Result<(), MailError> {
    match transport(cfg)?.test_connection().await {
        Ok(true) => Ok(()),
        Ok(false) => Err(MailError::Network("SMTP server did not answer".into())),
        Err(e) => Err(map_smtp(e)),
    }
}
