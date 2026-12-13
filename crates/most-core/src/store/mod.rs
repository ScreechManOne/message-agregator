//! Local cache (package 5).
//!
//! The SDK keeps state, crypto keys, the event cache and the send queue (the offline outbox)
//! in a SQLite store under the core's data folder, see [`crate::client::CoreConfig`]. This
//! module adds what the SDK does not store: which bridge a room belongs to.
//!
//! Sliding Sync does not deliver the `m.bridge` state event of a room (the SDK's room list
//! asks for a fixed set of state), so the core fetches the room state once and remembers the
//! answer here, on disk, instead of asking again on every start.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::client::bridge::BridgeInfo;
use crate::client::bridge::service_of_protocol;

/// A room without a bridge is looked at again after this long (a bridge may be added later).
const NEGATIVE_TTL_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    /// Protocol id of the bridge; `None` when the room has no bridge.
    protocol: Option<String>,
    checked_ms: i64,
}

/// What the cache knows about a room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cached {
    /// Never looked at (or a stale negative answer): ask the server.
    Unknown,
    /// Looked at: the bridge, or `None` for a plain room.
    Known(Option<BridgeInfo>),
}

/// Remembers the bridge of every room. Memory only when built without a path.
#[derive(Debug, Default)]
pub struct BridgeCache {
    path: Option<PathBuf>,
    entries: Mutex<HashMap<String, Entry>>,
}

impl BridgeCache {
    /// A cache that is saved to `path` (a JSON file) and loaded from it when it exists.
    pub fn open(path: PathBuf) -> Self {
        let entries = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        Self {
            path: Some(path),
            entries: Mutex::new(entries),
        }
    }

    /// The cached answer for `room_id`.
    pub fn get(&self, room_id: &str, now_ms: i64) -> Cached {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        match entries.get(room_id) {
            Some(Entry {
                protocol: Some(protocol),
                ..
            }) => Cached::Known(Some(BridgeInfo {
                service: service_of_protocol(protocol),
                protocol: protocol.clone(),
            })),
            Some(Entry {
                protocol: None,
                checked_ms,
            }) if now_ms - checked_ms < NEGATIVE_TTL_MS => Cached::Known(None),
            _ => Cached::Unknown,
        }
    }

    /// Remembers the answer for `room_id` and saves the cache.
    pub fn put(&self, room_id: &str, info: Option<&BridgeInfo>, now_ms: i64) {
        let snapshot = {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            entries.insert(
                room_id.to_owned(),
                Entry {
                    protocol: info.map(|i| i.protocol.clone()),
                    checked_ms: now_ms,
                },
            );
            self.path
                .as_ref()
                .and_then(|_| serde_json::to_string(&*entries).ok())
        };
        if let (Some(path), Some(json)) = (&self.path, snapshot) {
            // A failed save only costs a new lookup after the next start.
            let _ = std::fs::write(path, json);
        }
    }

    /// Drops everything (logout).
    pub fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        if let Some(path) = &self.path {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use most_types::ServiceKind;

    fn telegram() -> BridgeInfo {
        BridgeInfo {
            service: ServiceKind::Telegram,
            protocol: "telegram".into(),
        }
    }

    #[test]
    fn remembers_bridges_and_plain_rooms() {
        let cache = BridgeCache::default();
        assert_eq!(cache.get("!a", 0), Cached::Unknown);
        cache.put("!a", Some(&telegram()), 0);
        cache.put("!b", None, 0);
        assert_eq!(cache.get("!a", 10), Cached::Known(Some(telegram())));
        assert_eq!(cache.get("!b", 10), Cached::Known(None));
    }

    #[test]
    fn plain_rooms_are_rechecked_after_a_day_but_bridges_are_not() {
        let cache = BridgeCache::default();
        cache.put("!a", Some(&telegram()), 0);
        cache.put("!b", None, 0);
        let later = NEGATIVE_TTL_MS + 1;
        assert_eq!(cache.get("!a", later), Cached::Known(Some(telegram())));
        assert_eq!(cache.get("!b", later), Cached::Unknown);
    }

    #[test]
    fn survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bridges.json");
        BridgeCache::open(path.clone()).put("!a", Some(&telegram()), 5);
        let reopened = BridgeCache::open(path);
        assert_eq!(reopened.get("!a", 6), Cached::Known(Some(telegram())));
        reopened.clear();
        assert_eq!(reopened.get("!a", 6), Cached::Unknown);
    }
}
