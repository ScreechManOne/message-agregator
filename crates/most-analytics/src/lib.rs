//! Domain events and metrics (concept, sections 4.8 and 7.5).
//!
//! Every meaningful action is recorded as an [`Event`] through an
//! [`EventSink`]. Events carry metadata only: **never message text**.
//! Metrics are computed from events through [`MetricsQuery`]. Both have
//! stub implementations for now; the dashboard comes later.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use most_types::ServiceKind;
use serde::{Deserialize, Serialize};

/// Event names in `object.action` form, shared with webhooks and the public API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EventName {
    #[serde(rename = "message.received")]
    MessageReceived,
    #[serde(rename = "message.sent")]
    MessageSent,
    #[serde(rename = "conversation.assigned")]
    ConversationAssigned,
    #[serde(rename = "conversation.status_changed")]
    ConversationStatusChanged,
    #[serde(rename = "call.started")]
    CallStarted,
    #[serde(rename = "call.ended")]
    CallEnded,
    #[serde(rename = "account.connected")]
    AccountConnected,
    #[serde(rename = "account.disconnected")]
    AccountDisconnected,
}

impl EventName {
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

/// A domain event. Metadata only, by design there is no field for content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub name: EventName,
    /// Milliseconds since the Unix epoch.
    pub occurred_at_ms: u64,
    pub service: Option<ServiceKind>,
    pub conversation_id: Option<String>,
    pub operator_id: Option<String>,
}

impl Event {
    /// Creates an event stamped with the current time.
    pub fn now(name: EventName) -> Self {
        let occurred_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        Self {
            name,
            occurred_at_ms,
            service: None,
            conversation_id: None,
            operator_id: None,
        }
    }

    pub fn with_service(mut self, service: ServiceKind) -> Self {
        self.service = Some(service);
        self
    }

    pub fn with_conversation(mut self, id: impl Into<String>) -> Self {
        self.conversation_id = Some(id.into());
        self
    }

    pub fn with_operator(mut self, id: impl Into<String>) -> Self {
        self.operator_id = Some(id.into());
        self
    }
}

/// Errors from recording or querying analytics.
#[derive(Debug, thiserror::Error)]
pub enum AnalyticsError {
    #[error("event storage is unavailable")]
    Unavailable,
}

/// Where events are written. The production sink will append to the
/// `events` table in PostgreSQL.
pub trait EventSink: Send + Sync {
    fn record(&self, event: Event) -> Result<(), AnalyticsError>;
}

/// Metrics the dashboard will show (concept, section 4.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Metric {
    FirstResponseTime,
    ResolutionTime,
    ConversationsByChannel,
    OperatorLoad,
    FirstContactResolution,
    SlaBreaches,
    Calls,
    CustomerRating,
}

/// The result of a metric query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MetricValue {
    NoData,
    Number { value: f64 },
}

/// How metrics are computed from events.
pub trait MetricsQuery: Send + Sync {
    fn query(&self, metric: Metric) -> Result<MetricValue, AnalyticsError>;
}

/// Keeps events in memory. Useful for tests and as a stub sink.
#[derive(Debug, Default)]
pub struct MemoryEventSink {
    events: Mutex<Vec<Event>>,
}

impl MemoryEventSink {
    /// A copy of every recorded event, oldest first.
    pub fn events(&self) -> Vec<Event> {
        self.events
            .lock()
            .map(|events| events.clone())
            .unwrap_or_default()
    }
}

impl EventSink for MemoryEventSink {
    fn record(&self, event: Event) -> Result<(), AnalyticsError> {
        self.events
            .lock()
            .map_err(|_| AnalyticsError::Unavailable)?
            .push(event);
        Ok(())
    }
}

/// Stub metrics: always "no data" until the dashboard is built.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoMetrics;

impl MetricsQuery for NoMetrics {
    fn query(&self, _metric: Metric) -> Result<MetricValue, AnalyticsError> {
        Ok(MetricValue::NoData)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_sink_keeps_events_in_order() {
        let sink = MemoryEventSink::default();
        sink.record(Event::now(EventName::AccountConnected).with_service(ServiceKind::Telegram))
            .unwrap();
        sink.record(Event::now(EventName::MessageReceived).with_conversation("c1"))
            .unwrap();

        let names: Vec<_> = sink.events().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["account.connected", "message.received"]);
    }

    #[test]
    fn stub_metrics_have_no_data() {
        assert_eq!(
            NoMetrics.query(Metric::SlaBreaches).unwrap(),
            MetricValue::NoData
        );
    }
}
