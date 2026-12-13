//! Email connector for Most: IMAP IDLE, SMTP and the `Connector` contract.
//!
//! * [`EmailConnector`] implements [`most_connector::Connector`] for `ServiceKind::Email`.
//!   The wizard asks for an address and an app password, checks both IMAP and SMTP and
//!   starts a [`mailbox::MailboxHandle`].
//! * A mailbox keeps IMAP IDLE open, reconnects with backoff, reports the standard
//!   `ConnectionState`s and hands every new mail to a [`mailbox::MailSink`] as a unified
//!   `most_types::Message`. Mail is grouped into threads by `Message-ID`, `In-Reply-To` and
//!   `References` ([`thread`]); the HTML part is kept for the "show as email" view.
//! * Replies go out through SMTP with [`lettre`](https://docs.rs/lettre).
//! * `message.received` and `message.sent` events carry metadata only; passwords are wrapped
//!   in [`secret::Secret`] and never printed.
//!
//! Delivering mail to Matrix (the application service side) is the job of the service that
//! embeds this crate: it implements `MailSink`.

pub mod config;
pub mod connector;
pub mod convert;
pub mod error;
pub mod imap;
pub mod mailbox;
pub mod oauth;
pub mod parse;
pub mod providers;
pub mod secret;
pub mod smtp;
pub mod thread;

pub use connector::EmailConnector;
