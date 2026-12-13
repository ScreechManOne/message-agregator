//! Plan checks. **The only place** that decides what a plan allows
//! (concept, section 8). Other code asks [`is_allowed`] instead of
//! matching on plans itself.

use most_types::ServiceKind;
use serde::{Deserialize, Serialize};

/// Subscription plan of a user or workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plan {
    Free,
    Business,
}

/// Something a plan may or may not include.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "service", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Feature {
    /// Connecting a messaging service.
    Service(ServiceKind),
    /// Workspaces, operators, assignment, SLA.
    Teams,
    /// Answering calls where the network API allows it.
    Calls,
    /// The analytics dashboard.
    Analytics,
    /// SSO and audit log.
    Sso,
}

/// Whether `plan` includes `feature`.
pub fn is_allowed(plan: Plan, feature: Feature) -> bool {
    match plan {
        Plan::Business => true,
        Plan::Free => match feature {
            Feature::Service(service) => !service.is_business(),
            Feature::Teams | Feature::Calls | Feature::Analytics | Feature::Sso => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_plan_has_every_personal_service() {
        for service in ServiceKind::ALL.into_iter().filter(|s| !s.is_business()) {
            assert!(
                is_allowed(Plan::Free, Feature::Service(service)),
                "{service:?}"
            );
        }
    }

    #[test]
    fn business_features_need_business_plan() {
        for feature in [
            Feature::Service(ServiceKind::Slack),
            Feature::Teams,
            Feature::Calls,
            Feature::Analytics,
        ] {
            assert!(!is_allowed(Plan::Free, feature), "{feature:?}");
            assert!(is_allowed(Plan::Business, feature), "{feature:?}");
        }
    }
}
