//! The attempts limit for client secrets (SERVER-5). Each failed try of a
//! client makes its next wait longer, from 1 second doubling to 60. That wait
//! is always on. A cap on the tries of all clients in a minute is on only if
//! `config.toml` sets one. Addresses are not used: behind a proxy they are all
//! the proxy's.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
const WINDOW: Duration = Duration::from_secs(60);
/// A client that has not failed for this long starts again at 1 second.
const FORGET: Duration = Duration::from_secs(600);
/// Failures are kept per name a caller made up, so there must be a bound.
const MAX_KEPT: usize = 4096;

struct Failures {
    count: u32,
    last: Instant,
    wait_until: Instant,
}

#[derive(Default)]
pub struct Attempts {
    clients: HashMap<String, Failures>,
    /// The tries of the last minute; kept only while there is a `cap`.
    taken: VecDeque<Instant>,
    /// Tries a minute in all, or none.
    cap: Option<usize>,
}

impl Attempts {
    pub fn with_cap(cap: Option<usize>) -> Self {
        Self {
            cap,
            ..Self::default()
        }
    }

    /// Asks to try `client`. `Err` holds how long to wait; such an answer is
    /// not a try. `Ok` takes one of the tries of the minute, if there is a cap.
    pub fn take(&mut self, client: &str, now: Instant) -> Result<(), Duration> {
        while self
            .taken
            .front()
            .is_some_and(|&t| now.duration_since(t) >= WINDOW)
        {
            self.taken.pop_front();
        }
        if let Some(failures) = self.clients.get(client)
            && failures.wait_until > now
        {
            return Err(failures.wait_until - now);
        }
        let Some(cap) = self.cap else {
            return Ok(());
        };
        if self.taken.len() >= cap {
            // The oldest try leaves the minute first.
            let first = self.taken.front().copied().unwrap_or(now);
            return Err((first + WINDOW)
                .saturating_duration_since(now)
                .max(FIRST_WAIT));
        }
        self.taken.push_back(now);
        Ok(())
    }

    /// A try that was refused for its secret.
    pub fn failed(&mut self, client: &str, now: Instant) {
        if self.clients.len() >= MAX_KEPT && !self.clients.contains_key(client) {
            self.clients
                .retain(|_, f| now.duration_since(f.last) < FORGET);
            if self.clients.len() >= MAX_KEPT {
                // Still full of live names: drop the one that failed longest ago.
                let oldest = self
                    .clients
                    .iter()
                    .min_by_key(|(_, f)| f.last)
                    .map(|(k, _)| k.clone());
                if let Some(oldest) = oldest {
                    self.clients.remove(&oldest);
                }
            }
        }
        let entry = self.clients.entry(client.to_owned()).or_insert(Failures {
            count: 0,
            last: now,
            wait_until: now,
        });
        if now.duration_since(entry.last) >= FORGET {
            entry.count = 0;
        }
        entry.count = entry.count.saturating_add(1);
        entry.last = now;
        let wait = FIRST_WAIT
            .saturating_mul(1u32 << (entry.count - 1).min(6))
            .min(LONGEST_WAIT);
        entry.wait_until = now + wait;
    }

    /// A try that was accepted: the client starts again at 1 second.
    pub fn succeeded(&mut self, client: &str) {
        self.clients.remove(client);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/auth_limit.rs"]
mod tests;
