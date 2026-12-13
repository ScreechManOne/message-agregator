//! Decides whether an incoming message raises a system notification.
//!
//! Pure logic without any Tauri types, so it is covered by unit tests. Order of checks:
//! notifications switched off, own messages, person rule, service rule, quiet hours.

use most_types::ServiceKind;
use serde::{Deserialize, Serialize};
use specta::Type;

/// Minutes in a day.
const DAY_MINUTES: u16 = 24 * 60;

/// What a rule does to notifications.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RuleMode {
    /// The rule says nothing, the next check decides.
    #[default]
    Inherit,
    /// Always notify, even during quiet hours.
    Always,
    /// Never notify.
    Never,
}

/// Daily interval without notifications, in minutes since local midnight.
/// It may wrap past midnight (for example 22:00 to 08:00).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct QuietHours {
    /// Start, `0..1440`.
    pub start_minute: u16,
    /// End (exclusive), `0..1440`.
    pub end_minute: u16,
}

impl QuietHours {
    /// Whether `minute` (since local midnight) falls into the interval.
    /// An interval with equal start and end is empty.
    pub fn contains(&self, minute: u16) -> bool {
        let minute = minute % DAY_MINUTES;
        let (start, end) = (
            self.start_minute % DAY_MINUTES,
            self.end_minute % DAY_MINUTES,
        );
        match start.cmp(&end) {
            std::cmp::Ordering::Equal => false,
            std::cmp::Ordering::Less => (start..end).contains(&minute),
            std::cmp::Ordering::Greater => minute >= start || minute < end,
        }
    }
}

/// Rule for one service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ServiceRule {
    /// The service.
    pub service: ServiceKind,
    /// What to do.
    pub mode: RuleMode,
}

/// Rule for one person. `key` is a merged contact id or, for unknown senders, the sender id
/// inside the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PersonRule {
    /// Contact id or external sender id.
    pub key: String,
    /// What to do.
    pub mode: RuleMode,
}

/// User settings of notifications.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct NotifySettings {
    /// Master switch.
    pub enabled: bool,
    /// Show the text of the message in the notification.
    pub show_preview: bool,
    /// Quiet hours, if any.
    pub quiet_hours: Option<QuietHours>,
    /// Rules by service.
    pub services: Vec<ServiceRule>,
    /// Rules by person.
    pub people: Vec<PersonRule>,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            show_preview: true,
            quiet_hours: None,
            services: Vec::new(),
            people: Vec::new(),
        }
    }
}

/// Facts about a message needed for the decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming<'a> {
    /// Service of the conversation, if known.
    pub service: Option<&'a ServiceKind>,
    /// Merged contact id of the sender, if any.
    pub contact: Option<&'a str>,
    /// Id of the sender inside the service.
    pub external_id: &'a str,
    /// The message was written by the user.
    pub is_self: bool,
}

/// Why a notification is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suppressed {
    /// Notifications are switched off.
    Disabled,
    /// The user wrote the message.
    OwnMessage,
    /// A rule for the person says never.
    PersonRule,
    /// A rule for the service says never.
    ServiceRule,
    /// Quiet hours are active.
    QuietHours,
}

/// Outcome of [`decide`].
pub type Decision = Result<(), Suppressed>;

/// Decides whether to notify. `minute_of_day` is the local time in minutes since midnight.
pub fn decide(settings: &NotifySettings, msg: &Incoming<'_>, minute_of_day: u16) -> Decision {
    if !settings.enabled {
        return Err(Suppressed::Disabled);
    }
    if msg.is_self {
        return Err(Suppressed::OwnMessage);
    }
    let person = settings.people.iter().find(|rule| {
        rule.mode != RuleMode::Inherit
            && (Some(rule.key.as_str()) == msg.contact || rule.key == msg.external_id)
    });
    match person.map(|rule| rule.mode) {
        Some(RuleMode::Never) => return Err(Suppressed::PersonRule),
        Some(RuleMode::Always) => return Ok(()),
        _ => {}
    }
    let service = msg.service.and_then(|kind| {
        settings
            .services
            .iter()
            .find(|rule| rule.mode != RuleMode::Inherit && &rule.service == kind)
    });
    match service.map(|rule| rule.mode) {
        Some(RuleMode::Never) => return Err(Suppressed::ServiceRule),
        Some(RuleMode::Always) => return Ok(()),
        _ => {}
    }
    match settings.quiet_hours {
        Some(quiet) if quiet.contains(minute_of_day) => Err(Suppressed::QuietHours),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(service: Option<&ServiceKind>) -> Incoming<'_> {
        Incoming {
            service,
            contact: Some("c1"),
            external_id: "ext1",
            is_self: false,
        }
    }

    fn hm(h: u16, m: u16) -> u16 {
        h * 60 + m
    }

    #[test]
    fn quiet_hours_within_one_day() {
        let q = QuietHours {
            start_minute: hm(13, 0),
            end_minute: hm(14, 0),
        };
        assert!(q.contains(hm(13, 0)));
        assert!(q.contains(hm(13, 59)));
        assert!(!q.contains(hm(14, 0)));
        assert!(!q.contains(hm(12, 59)));
    }

    #[test]
    fn quiet_hours_wrap_past_midnight() {
        let q = QuietHours {
            start_minute: hm(22, 0),
            end_minute: hm(8, 0),
        };
        assert!(q.contains(hm(23, 30)));
        assert!(q.contains(hm(0, 0)));
        assert!(q.contains(hm(7, 59)));
        assert!(!q.contains(hm(8, 0)));
        assert!(!q.contains(hm(12, 0)));
        assert!(q.contains(hm(22, 0)));
    }

    #[test]
    fn empty_quiet_interval_never_matches() {
        let q = QuietHours {
            start_minute: 100,
            end_minute: 100,
        };
        assert!(!(0..DAY_MINUTES).any(|m| q.contains(m)));
    }

    #[test]
    fn default_settings_notify() {
        let tg = ServiceKind::Telegram;
        assert_eq!(
            decide(&NotifySettings::default(), &msg(Some(&tg)), hm(12, 0)),
            Ok(())
        );
    }

    #[test]
    fn master_switch_and_own_messages() {
        let tg = ServiceKind::Telegram;
        let off = NotifySettings {
            enabled: false,
            ..Default::default()
        };
        assert_eq!(decide(&off, &msg(Some(&tg)), 0), Err(Suppressed::Disabled));
        let own = Incoming {
            is_self: true,
            ..msg(Some(&tg))
        };
        assert_eq!(
            decide(&NotifySettings::default(), &own, 0),
            Err(Suppressed::OwnMessage)
        );
    }

    #[test]
    fn quiet_hours_suppress() {
        let tg = ServiceKind::Telegram;
        let settings = NotifySettings {
            quiet_hours: Some(QuietHours {
                start_minute: hm(22, 0),
                end_minute: hm(8, 0),
            }),
            ..Default::default()
        };
        assert_eq!(
            decide(&settings, &msg(Some(&tg)), hm(23, 0)),
            Err(Suppressed::QuietHours)
        );
        assert_eq!(decide(&settings, &msg(Some(&tg)), hm(9, 0)), Ok(()));
    }

    #[test]
    fn service_rules() {
        let (tg, mail) = (ServiceKind::Telegram, ServiceKind::Email);
        let settings = NotifySettings {
            quiet_hours: Some(QuietHours {
                start_minute: 0,
                end_minute: hm(23, 59),
            }),
            services: vec![
                ServiceRule {
                    service: ServiceKind::Telegram,
                    mode: RuleMode::Always,
                },
                ServiceRule {
                    service: ServiceKind::Email,
                    mode: RuleMode::Never,
                },
            ],
            ..Default::default()
        };
        assert_eq!(decide(&settings, &msg(Some(&tg)), hm(3, 0)), Ok(()));
        assert_eq!(
            decide(&settings, &msg(Some(&mail)), hm(3, 0)),
            Err(Suppressed::ServiceRule)
        );
        // Unknown service falls back to quiet hours.
        assert_eq!(
            decide(&settings, &msg(None), hm(3, 0)),
            Err(Suppressed::QuietHours)
        );
    }

    #[test]
    fn person_rule_beats_service_rule() {
        let mail = ServiceKind::Email;
        let mut settings = NotifySettings {
            services: vec![ServiceRule {
                service: ServiceKind::Email,
                mode: RuleMode::Never,
            }],
            people: vec![PersonRule {
                key: "c1".into(),
                mode: RuleMode::Always,
            }],
            ..Default::default()
        };
        assert_eq!(decide(&settings, &msg(Some(&mail)), 0), Ok(()));
        settings.people[0].mode = RuleMode::Never;
        assert_eq!(
            decide(&settings, &msg(Some(&mail)), 0),
            Err(Suppressed::PersonRule)
        );
        // A person is also matched by the sender id when there is no contact.
        settings.people[0].key = "ext1".into();
        let unknown = Incoming {
            contact: None,
            ..msg(Some(&mail))
        };
        assert_eq!(decide(&settings, &unknown, 0), Err(Suppressed::PersonRule));
        // Inherit does nothing.
        settings.people[0].mode = RuleMode::Inherit;
        assert_eq!(decide(&settings, &unknown, 0), Err(Suppressed::ServiceRule));
    }

    #[test]
    fn settings_json_roundtrip_with_missing_fields() {
        let parsed: NotifySettings = serde_json::from_str("{\"enabled\":false}").expect("parse");
        assert!(!parsed.enabled);
        assert!(parsed.show_preview);
        assert!(parsed.services.is_empty());
    }
}
