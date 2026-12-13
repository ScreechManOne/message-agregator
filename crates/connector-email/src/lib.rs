//! Email connector (IMAP IDLE + SMTP). Stub: describes the contract only.

use most_connector::{Capabilities, ConnectionState, Connector, FieldKind, LoginStep, ServiceKind};

/// Connects a personal mailbox over IMAP and SMTP.
#[derive(Debug, Default)]
pub struct EmailConnector;

impl Connector for EmailConnector {
    fn service(&self) -> ServiceKind {
        ServiceKind::Email
    }

    fn login_steps(&self) -> Vec<LoginStep> {
        vec![
            LoginStep::Input {
                id: "address".into(),
                label: "Email address".into(),
                kind: FieldKind::Email,
            },
            LoginStep::Input {
                id: "app_password".into(),
                label: "App password".into(),
                kind: FieldKind::Password,
            },
        ]
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            replies: true,
            threads: true,
            max_file_size: Some(25 * 1024 * 1024),
            ..Capabilities::default()
        }
    }

    fn state(&self) -> Option<ConnectionState> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_address_then_password() {
        let steps = EmailConnector.login_steps();
        assert_eq!(steps.len(), 2);
        assert!(matches!(
            steps[0],
            LoginStep::Input {
                kind: FieldKind::Email,
                ..
            }
        ));
    }
}
