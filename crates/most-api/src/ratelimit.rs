//! Limits wrong passwords: too many failures from one email or one address stop the logins
//! for a while. State is kept in memory; a restart clears it, which is acceptable because the
//! limit only has to slow guessing down.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Failed attempts allowed per key inside [`WINDOW`].
pub(crate) const MAX_FAILURES: u32 = 8;
/// Length of the counting window.
pub(crate) const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Keys remembered at most; the oldest entries are dropped beyond that.
const MAX_KEYS: usize = 10_000;

#[derive(Debug, Default)]
pub(crate) struct LoginLimiter {
    failures: Mutex<HashMap<String, (u32, Instant)>>,
}

impl LoginLimiter {
    /// `Some(seconds to wait)` when the key is blocked.
    pub(crate) fn blocked(&self, key: &str) -> Option<u64> {
        let map = self.failures.lock().ok()?;
        let (count, since) = map.get(key)?;
        let elapsed = since.elapsed();
        (*count >= MAX_FAILURES && elapsed < WINDOW).then(|| (WINDOW - elapsed).as_secs() + 1)
    }

    /// Counts a failed attempt.
    pub(crate) fn fail(&self, key: &str) {
        let Ok(mut map) = self.failures.lock() else {
            return;
        };
        if map.len() >= MAX_KEYS {
            map.retain(|_, (_, since)| since.elapsed() < WINDOW);
            if map.len() >= MAX_KEYS {
                map.clear();
            }
        }
        let entry = map.entry(key.to_owned()).or_insert((0, Instant::now()));
        if entry.1.elapsed() >= WINDOW {
            *entry = (0, Instant::now());
        }
        entry.0 += 1;
    }

    /// Forgets the failures of a key after a good login.
    pub(crate) fn clear(&self, key: &str) {
        if let Ok(mut map) = self.failures.lock() {
            map.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_too_many_failures_and_clears() {
        let limiter = LoginLimiter::default();
        for _ in 0..MAX_FAILURES - 1 {
            limiter.fail("a");
        }
        assert!(limiter.blocked("a").is_none());
        limiter.fail("a");
        assert!(limiter.blocked("a").is_some());
        assert!(limiter.blocked("b").is_none());
        limiter.clear("a");
        assert!(limiter.blocked("a").is_none());
    }
}
