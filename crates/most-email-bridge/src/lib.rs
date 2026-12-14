//! Email bridge for Most: a Matrix application service that turns mailboxes into rooms.
//!
//! Mail comes in through [`connector_email`] (IMAP IDLE), every thread becomes a private room
//! whose members are the owner and one ghost user per correspondent, and a message the owner
//! writes in such a room leaves as an SMTP reply from their own address. The service speaks
//! the mautrix bridgev2 provisioning API for logins, so the Most core and `most-bridges`
//! treat it like any other bridge.
//!
//! Layout: [`bridge`] holds the logic, [`http`] the endpoints, [`wizard`] the login steps,
//! [`discover`] and [`netguard`] find and vet mail servers, [`store`] persists state and
//! [`matrix`] talks to the homeserver.

pub mod bridge;
pub mod config;
pub mod crypto;
pub mod discover;
pub mod error;
pub mod http;
pub mod ids;
pub mod matrix;
pub mod netguard;
pub mod oauth;
pub mod secrets;
pub mod store;
pub mod wizard;
