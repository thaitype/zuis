//! The attempts limit for client secrets (SERVER-5). Each failed try of a
//! client makes its next wait longer, from 1 second doubling to 60, and at
//! most 30 tries a minute are taken in all. Addresses are not used: behind a
//! proxy they are all the proxy's.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
const WINDOW: Duration = Duration::from_secs(60);
const PER_WINDOW: usize = 30;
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
    taken: VecDeque<Instant>,
}

impl Attempts {
    /// Asks to try `client`. `Err` holds how long to wait; such an answer is
    /// not a try. `Ok` takes one of the tries of the minute.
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
        if self.taken.len() >= PER_WINDOW {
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
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn each_failure_doubles_the_wait_up_to_a_minute() {
        let mut a = Attempts::default();
        let mut now = Instant::now();
        let mut waits = Vec::new();
        for _ in 0..9 {
            a.take("c", now).unwrap();
            a.failed("c", now);
            let wait = a.take("c", now).unwrap_err();
            waits.push(wait.as_secs());
            now += wait;
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn a_wait_is_per_client_and_a_refused_try_is_not_a_try() {
        let mut a = Attempts::default();
        let now = Instant::now();
        a.take("a", now).unwrap();
        a.failed("a", now);
        assert!(a.take("a", now).is_err());
        assert!(a.take("a", now + Duration::from_millis(500)).is_err());
        assert!(a.take("b", now).is_ok(), "another client is not held up");
        // Asking again in the wait does not lengthen it.
        assert!(a.take("a", now + secs(1)).is_ok());
    }

    #[test]
    fn a_success_or_a_long_quiet_starts_again_at_one_second() {
        let mut a = Attempts::default();
        let mut now = Instant::now();
        for _ in 0..4 {
            a.take("c", now).unwrap();
            a.failed("c", now);
            now += secs(60);
        }
        a.take("c", now).unwrap();
        a.succeeded("c");
        a.take("c", now).unwrap();
        a.failed("c", now);
        assert_eq!(a.take("c", now).unwrap_err(), secs(1));
        let mut a = Attempts::default();
        let t = Instant::now();
        for i in 0..5 {
            a.failed("c", t + secs(i));
        }
        a.failed("c", t + secs(5000));
        assert_eq!(a.take("c", t + secs(5000)).unwrap_err(), secs(1));
    }

    #[test]
    fn thirty_tries_a_minute_in_all_whoever_tries() {
        let mut a = Attempts::default();
        let now = Instant::now();
        for i in 0..30 {
            a.take(&format!("c{i}"), now).unwrap();
        }
        let wait = a.take("fresh", now).unwrap_err();
        assert!(wait <= secs(60) && wait >= secs(1));
        assert!(a.take("fresh", now + secs(59)).is_err());
        assert!(a.take("fresh", now + secs(60)).is_ok());
    }

    #[test]
    fn names_made_up_by_a_caller_do_not_grow_the_table_without_end() {
        let mut a = Attempts::default();
        let now = Instant::now();
        for i in 0..MAX_KEPT * 2 {
            a.failed(&format!("c{i}"), now + Duration::from_millis(i as u64));
        }
        assert!(a.clients.len() <= MAX_KEPT);
    }
}
