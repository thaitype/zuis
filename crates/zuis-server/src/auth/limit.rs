//! The attempts limit for client secrets (@ref SERVER-8). Each failed try of a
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
/// The name of the password under this limit. It cannot be the name of a
/// client, which holds only letters, digits and `-`.
pub const PASSWORD: &str = "\0password";

struct Failures {
    count: u32,
    last: Instant,
    wait_until: Instant,
}

#[derive(Default)]
pub struct Attempts {
    /// The failures of the password: kept apart, so that no name a caller made
    /// up can push them out.
    password: Option<Failures>,
    /// Clients that exist. Clients are never deleted, and are few.
    clients: HashMap<String, Failures>,
    /// Names no client has, which a caller made up: they push out only each
    /// other.
    made_up: HashMap<String, Failures>,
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

    fn failures(&self, client: &str) -> Option<&Failures> {
        if client == PASSWORD {
            return self.password.as_ref();
        }
        self.clients
            .get(client)
            .or_else(|| self.made_up.get(client))
    }

    /// How long `client` must still wait after its failures, if it must. Nothing
    /// is taken.
    pub fn wait_left(&self, client: &str, now: Instant) -> Option<Duration> {
        self.failures(client)
            .filter(|f| f.wait_until > now)
            .map(|f| f.wait_until - now)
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
        if let Some(wait) = self.wait_left(client, now) {
            return Err(wait);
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

    /// A try that was refused for its secret. `exists` is whether a client of
    /// that name exists; it does not matter for the password.
    pub fn failed(&mut self, client: &str, exists: bool, now: Instant) {
        let mut entry = if client == PASSWORD {
            self.password.take()
        } else {
            self.clients
                .remove(client)
                .or_else(|| self.made_up.remove(client))
        }
        .unwrap_or(Failures {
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
        if client == PASSWORD {
            self.password = Some(entry);
            return;
        }
        let table = if exists {
            &mut self.clients
        } else {
            &mut self.made_up
        };
        if table.len() >= MAX_KEPT {
            table.retain(|_, f| now.duration_since(f.last) < FORGET);
            if table.len() >= MAX_KEPT {
                // Still full of live names: drop the one that failed longest ago.
                let oldest = table
                    .iter()
                    .min_by_key(|(_, f)| f.last)
                    .map(|(k, _)| k.clone());
                if let Some(oldest) = oldest {
                    table.remove(&oldest);
                }
            }
        }
        table.insert(client.to_owned(), entry);
    }

    /// A try that was accepted: the client starts again at 1 second.
    pub fn succeeded(&mut self, client: &str) {
        if client == PASSWORD {
            self.password = None;
        }
        self.clients.remove(client);
        self.made_up.remove(client);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/auth_limit.rs"]
mod tests;
