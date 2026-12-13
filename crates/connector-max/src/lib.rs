//! MAX connector over the official HTTP API. Stub: describes the contract only.

use most_connector::{Capabilities, ConnectionState, Connector, FieldKind, LoginStep, ServiceKind};

/// Connects a personal MAX account by phone number.
#[derive(Debug, Default)]
pub struct MaxConnector;

impl Connector for MaxConnector {
    fn service(&self) -> ServiceKind {
        ServiceKind::Max
    }

    fn login_steps(&self) -> Vec<LoginStep> {
        vec![
            LoginStep::Input {
                id: "phone".into(),
                label: "Phone number".into(),
                kind: FieldKind::Phone,
            },
            LoginStep::Input {
                id: "code".into(),
                label: "Confirmation code".into(),
                kind: FieldKind::Code,
            },
        ]
    }

    /// Filled in when the connector is implemented.
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn state(&self) -> Option<ConnectionState> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_phone_then_code() {
        let kinds: Vec<_> = MaxConnector
            .login_steps()
            .into_iter()
            .map(|step| match step {
                LoginStep::Input { kind, .. } => kind,
                other => panic!("unexpected step {other:?}"),
            })
            .collect();
        assert_eq!(kinds, [FieldKind::Phone, FieldKind::Code]);
    }
}
