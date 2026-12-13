//! A mailbox whose server is down reports a transient disconnect and keeps trying.

use std::time::Duration;

use connector_email::config::{Auth, MailboxConfig, Security, ServerConfig};
use connector_email::mailbox::{Deps, MailboxHandle};
use connector_email::secret::Secret;
use most_connector::ConnectionState;
use most_types::AccountId;

#[tokio::test(flavor = "multi_thread")]
async fn unreachable_server_is_a_transient_disconnect() {
    let cfg = MailboxConfig::new(
        "a@example.com",
        ServerConfig::new("127.0.0.1", 1, Security::Plain),
        ServerConfig::new("127.0.0.1", 1, Security::Plain),
        Auth::Password {
            user: "a".into(),
            password: Secret::new("x"),
        },
    );
    let h = MailboxHandle::spawn(AccountId::new("a"), cfg, Deps::null());
    let mut rx = h.subscribe_state();
    tokio::time::timeout(
        Duration::from_secs(10),
        rx.wait_for(|s| *s == ConnectionState::TransientDisconnect),
    )
    .await
    .expect("no transient disconnect")
    .unwrap();
    // Still alive and retrying: stopping must return promptly.
    tokio::time::timeout(Duration::from_secs(5), h.stop())
        .await
        .expect("stop hangs");
}
