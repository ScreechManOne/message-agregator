//! `PgEventSink`: appends events to the PostgreSQL `events` table.
//!
//! The table is created by the migrations of `most-api`. Recording is cheap: events go into a
//! bounded in-memory queue and a background task writes them in batches, so a slow database
//! never blocks the user action that produced the event (see [`EventSink`]).

use sqlx::PgPool;
use tokio::sync::{mpsc, oneshot};

use crate::{AnalyticsError, Event, EventSink};

/// Events waiting for the writer. When the queue is full new events are rejected.
const QUEUE_CAPACITY: usize = 4096;
/// Largest number of events written in one transaction.
const BATCH: usize = 256;

#[derive(Debug)]
enum Message {
    Event(Box<Event>),
    Flush(oneshot::Sender<()>),
}

/// Event sink backed by the `events` table.
///
/// Must be created inside a Tokio runtime: [`PgEventSink::spawn`] starts the writer task.
/// The task ends when the last clone of the sink is dropped, after writing what is queued.
#[derive(Debug, Clone)]
pub struct PgEventSink {
    tx: mpsc::Sender<Message>,
}

impl PgEventSink {
    /// Starts the background writer for `pool` and returns the sink.
    pub fn spawn(pool: PgPool) -> Self {
        let (tx, rx) = mpsc::channel(QUEUE_CAPACITY);
        tokio::spawn(writer(pool, rx));
        Self { tx }
    }

    /// Waits until everything recorded so far has been written (or failed to write).
    ///
    /// For tests and graceful shutdown; normal code never needs to wait.
    pub async fn flush(&self) {
        let (done, wait) = oneshot::channel();
        if self.tx.send(Message::Flush(done)).await.is_ok() {
            let _ = wait.await;
        }
    }
}

impl EventSink for PgEventSink {
    fn record(&self, event: Event) -> Result<(), AnalyticsError> {
        self.tx
            .try_send(Message::Event(Box::new(event)))
            .map_err(|_| AnalyticsError::Unavailable)
    }
}

async fn writer(pool: PgPool, mut rx: mpsc::Receiver<Message>) {
    let mut buffer = Vec::with_capacity(BATCH);
    loop {
        let mut flushes = Vec::new();
        let Some(first) = rx.recv().await else { return };
        let mut pending = Some(first);
        while let Some(message) = pending.take() {
            match message {
                Message::Event(event) => buffer.push(*event),
                Message::Flush(done) => flushes.push(done),
            }
            if buffer.len() >= BATCH {
                break;
            }
            pending = rx.try_recv().ok();
        }
        if let Err(error) = write_batch(&pool, &buffer).await {
            // The user action already succeeded; losing analytics is acceptable, a crash is not.
            tracing::warn!(%error, lost = buffer.len(), "failed to write events");
        }
        buffer.clear();
        for done in flushes {
            let _ = done.send(());
        }
    }
}

async fn write_batch(pool: &PgPool, events: &[Event]) -> Result<(), sqlx::Error> {
    if events.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    for event in events {
        let service = event
            .service
            .and_then(|s| serde_json::to_value(s).ok())
            .and_then(|v| v.as_str().map(str::to_owned));
        sqlx::query(
            "insert into events (id, ts_ms, kind, service, account_id, conversation_id, actor, meta) \
             values ($1, $2, $3, $4, $5, $6, $7, $8) on conflict (id) do nothing",
        )
        .bind(&event.id)
        .bind(event.ts.0)
        .bind(event.kind.as_str())
        .bind(service)
        .bind(event.account.as_ref().map(|a| a.as_str()))
        .bind(event.conversation.as_ref().map(|c| c.as_str()))
        .bind(event.actor.as_ref().map(|u| u.as_str()))
        .bind(sqlx::types::Json(&event.meta))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}
