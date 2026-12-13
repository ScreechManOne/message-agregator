//! Domain events and metrics (concept, sections 4.8 and 7.5).
//!
//! Every meaningful action is recorded as an [`Event`] through an [`EventSink`]. Events carry
//! **metadata only: never message text**, there is deliberately no field for content. Metrics
//! are computed from events through [`MetricsQuery`]. Both have stub implementations for now;
//! the dashboard comes later.
//!
//! The production sink is `pg::PgEventSink` (feature `postgres`, table `events`, whose
//! migration lives in `most-api`).

#[cfg(feature = "postgres")]
pub mod pg;

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use most_types::{AccountId, ConversationId, ServiceKind, TimestampMs, UserId};
use serde::{Deserialize, Serialize};
use specta::Type;

/// Kind of an event, in `object.action` form, shared with webhooks and the public API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[non_exhaustive]
pub enum EventKind {
    /// A message arrived.
    #[serde(rename = "message.received")]
    MessageReceived,
    /// The user sent a message.
    #[serde(rename = "message.sent")]
    MessageSent,
    /// A conversation was assigned to an operator.
    #[serde(rename = "conversation.assigned")]
    ConversationAssigned,
    /// The status of a conversation changed (open, resolved...).
    #[serde(rename = "conversation.status_changed")]
    ConversationStatusChanged,
    /// A call started.
    #[serde(rename = "call.started")]
    CallStarted,
    /// A call ended.
    #[serde(rename = "call.ended")]
    CallEnded,
    /// An account was connected.
    #[serde(rename = "account.connected")]
    AccountConnected,
    /// An account was disconnected.
    #[serde(rename = "account.disconnected")]
    AccountDisconnected,
}

impl EventKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::MessageReceived,
        Self::MessageSent,
        Self::ConversationAssigned,
        Self::ConversationStatusChanged,
        Self::CallStarted,
        Self::CallEnded,
        Self::AccountConnected,
        Self::AccountDisconnected,
    ];

    /// The wire name, for example `message.received`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MessageReceived => "message.received",
            Self::MessageSent => "message.sent",
            Self::ConversationAssigned => "conversation.assigned",
            Self::ConversationStatusChanged => "conversation.status_changed",
            Self::CallStarted => "call.started",
            Self::CallEnded => "call.ended",
            Self::AccountConnected => "account.connected",
            Self::AccountDisconnected => "account.disconnected",
        }
    }
}

/// A domain event. Metadata only, never message text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Event {
    /// Unique identifier of the event.
    pub id: String,
    /// When the event happened.
    pub ts: TimestampMs,
    /// What happened.
    pub kind: EventKind,
    /// Service involved, if any.
    pub service: Option<ServiceKind>,
    /// Account involved, if any.
    pub account: Option<AccountId>,
    /// Conversation involved, if any.
    pub conversation: Option<ConversationId>,
    /// Who did it: the user or an operator. `None` for incoming events.
    pub actor: Option<UserId>,
    /// Extra facts as short key/value pairs (for example `status=resolved`). Must never hold
    /// message text, names or addresses.
    pub meta: BTreeMap<String, String>,
}

static NEXT_EVENT: AtomicU64 = AtomicU64::new(1);

impl Event {
    /// Creates an event stamped with the current time and a process-unique id.
    pub fn now(kind: EventKind) -> Self {
        let ts = TimestampMs::now();
        let n = NEXT_EVENT.fetch_add(1, Ordering::Relaxed);
        Self {
            id: format!("evt-{}-{n}", ts.0),
            ts,
            kind,
            service: None,
            account: None,
            conversation: None,
            actor: None,
            meta: BTreeMap::new(),
        }
    }

    /// Sets the service.
    pub fn with_service(mut self, service: ServiceKind) -> Self {
        self.service = Some(service);
        self
    }

    /// Sets the account.
    pub fn with_account(mut self, account: AccountId) -> Self {
        self.account = Some(account);
        self
    }

    /// Sets the conversation.
    pub fn with_conversation(mut self, conversation: ConversationId) -> Self {
        self.conversation = Some(conversation);
        self
    }

    /// Sets the actor.
    pub fn with_actor(mut self, actor: UserId) -> Self {
        self.actor = Some(actor);
        self
    }

    /// Adds one metadata pair.
    pub fn with_meta(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.meta.insert(key.into(), value.into());
        self
    }
}

/// Errors from recording or querying analytics.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AnalyticsError {
    /// The event storage cannot be reached.
    #[error("event storage is unavailable")]
    Unavailable,
}

/// Where events are written. The production sink appends to the `events` table.
///
/// Recording must be cheap and must not block the caller for long; real sinks buffer.
/// A failing sink must never break the user action that produced the event: callers log the
/// error and carry on.
pub trait EventSink: Send + Sync {
    /// Records one event.
    fn record(&self, event: Event) -> Result<(), AnalyticsError>;
}

/// Sink that drops every event.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopSink;

impl EventSink for NoopSink {
    fn record(&self, _event: Event) -> Result<(), AnalyticsError> {
        Ok(())
    }
}

/// Sink that keeps events in memory, for tests.
#[derive(Debug, Default)]
pub struct MemorySink {
    events: Mutex<Vec<Event>>,
}

impl MemorySink {
    /// A copy of every recorded event, oldest first.
    pub fn events(&self) -> Vec<Event> {
        self.events.lock().map(|e| e.clone()).unwrap_or_default()
    }

    /// Kinds of the recorded events, oldest first.
    pub fn kinds(&self) -> Vec<EventKind> {
        self.events().iter().map(|e| e.kind).collect()
    }
}

impl EventSink for MemorySink {
    fn record(&self, event: Event) -> Result<(), AnalyticsError> {
        self.events
            .lock()
            .map_err(|_| AnalyticsError::Unavailable)?
            .push(event);
        Ok(())
    }
}

/// Metrics the dashboard will show (concept, section 4.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Metric {
    /// Time to the first reply.
    FirstResponseTime,
    /// Time to resolution.
    ResolutionTime,
    /// Conversations split by channel.
    ConversationsByChannel,
    /// Load per operator.
    OperatorLoad,
    /// Resolved on first contact.
    FirstContactResolution,
    /// Breached SLAs.
    SlaBreaches,
    /// Calls.
    Calls,
    /// Customer rating.
    CustomerRating,
}

/// Result of a metric query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MetricValue {
    /// Nothing to show yet.
    NoData,
    /// A single number.
    Number {
        /// The value.
        value: f64,
    },
}

/// How metrics are computed from events.
#[async_trait]
pub trait MetricsQuery: Send + Sync {
    /// Computes one metric.
    async fn query(&self, metric: Metric) -> Result<MetricValue, AnalyticsError>;
}

/// Stub metrics: always "no data" until the dashboard is built.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoDataMetrics;

#[async_trait]
impl MetricsQuery for NoDataMetrics {
    async fn query(&self, _metric: Metric) -> Result<MetricValue, AnalyticsError> {
        Ok(MetricValue::NoData)
    }
}

/// Registers every public type of this crate in a specta collection.
pub fn register_types(types: specta::Types) -> specta::Types {
    types
        .register::<EventKind>()
        .register::<Event>()
        .register::<Metric>()
        .register::<MetricValue>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_sink_keeps_events_in_order() {
        let sink = MemorySink::default();
        sink.record(Event::now(EventKind::AccountConnected).with_service(ServiceKind::Telegram))
            .unwrap();
        sink.record(
            Event::now(EventKind::MessageReceived).with_conversation(ConversationId::new("c1")),
        )
        .unwrap();
        let names: Vec<_> = sink.events().iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(names, ["account.connected", "message.received"]);
        assert_eq!(
            sink.kinds(),
            [EventKind::AccountConnected, EventKind::MessageReceived]
        );
    }

    #[test]
    fn noop_sink_accepts_everything() {
        assert_eq!(NoopSink.record(Event::now(EventKind::CallStarted)), Ok(()));
    }

    #[test]
    fn event_ids_are_unique() {
        let a = Event::now(EventKind::MessageSent);
        let b = Event::now(EventKind::MessageSent);
        assert_ne!(a.id, b.id);
    }

    #[test]
    fn kinds_serialize_to_wire_names() {
        for kind in EventKind::ALL {
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!("\"{}\"", kind.as_str()));
            assert_eq!(serde_json::from_str::<EventKind>(&json).unwrap(), kind);
        }
    }

    #[test]
    fn event_roundtrip() {
        let event = Event::now(EventKind::ConversationStatusChanged)
            .with_service(ServiceKind::Email)
            .with_account(AccountId::new("a"))
            .with_conversation(ConversationId::new("c"))
            .with_actor(UserId::new("u"))
            .with_meta("status", "resolved");
        let json = serde_json::to_string(&event).unwrap();
        assert_eq!(serde_json::from_str::<Event>(&json).unwrap(), event);
    }

    #[test]
    fn metric_value_roundtrip() {
        for v in [MetricValue::NoData, MetricValue::Number { value: 1.5 }] {
            let json = serde_json::to_string(&v).unwrap();
            assert_eq!(serde_json::from_str::<MetricValue>(&json).unwrap(), v);
        }
        let json = serde_json::to_string(&Metric::SlaBreaches).unwrap();
        assert_eq!(json, "\"sla_breaches\"");
    }

    #[tokio::test]
    async fn stub_metrics_have_no_data() {
        assert_eq!(
            NoDataMetrics.query(Metric::SlaBreaches).await.unwrap(),
            MetricValue::NoData
        );
    }
}
