//! The setup code (@ref SERVER-5): 8 characters of Crockford base32, kept in memory
//! as a hash. It works once, ends after 30 minutes or a restart, and is void
//! after 5 wrong tries.

use std::time::{Duration, Instant};

use super::crypto;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
pub const LENGTH: usize = 8;
pub const LIFETIME: Duration = Duration::from_secs(30 * 60);
pub const WRONG_TRIES: u32 = 5;

/// What the person typed, as the code it means: upper case, no dashes or
/// spaces, and `O`, `I` and `L` read as Crockford says.
pub fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect()
}

fn digest(code: &str) -> String {
    zuis_store::auth::sha256_hex(code)
}

/// Why a code was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// There is no live code and a password is set (the caller knows that).
    None,
    /// The code is wrong, and the tries are not used up.
    Wrong,
    /// The code ended: its 30 minutes passed, or 5 wrong tries were made. A
    /// new one has been made.
    Ended(String),
}

struct Live {
    hash: String,
    born: Instant,
    wrong: u32,
}

#[derive(Default)]
pub struct Setup {
    live: Option<Live>,
}

impl Setup {
    /// Makes a new code, replacing any other, and returns it.
    pub fn issue(&mut self, now: Instant) -> Result<String, std::io::Error> {
        // 8 characters of 5 bits: 40 bits from 5 random bytes.
        let bytes = crypto::random(LENGTH)?;
        let code: String = bytes
            .iter()
            .map(|b| char::from(ALPHABET[usize::from(b & 31)]))
            .collect();
        self.live = Some(Live {
            hash: digest(&code),
            born: now,
            wrong: 0,
        });
        Ok(code)
    }

    /// Ends the code that is in play, if any.
    pub fn drop_code(&mut self) {
        self.live = None;
    }

    /// Whether a code is in play.
    pub fn is_live(&self, now: Instant) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| now.duration_since(l.born) < LIFETIME)
    }

    /// Takes `typed` if it is the live code, which then ends. `password_set`
    /// says whether a replacement is wanted when this code ended: with a
    /// password set, nothing is printed and the person asks for a code again.
    pub fn take(&mut self, typed: &str, now: Instant, password_set: bool) -> Result<(), Refusal> {
        let Some(live) = &mut self.live else {
            return if password_set {
                Err(Refusal::None)
            } else {
                self.renew(now)
            };
        };
        if now.duration_since(live.born) >= LIFETIME {
            self.live = None;
            return if password_set {
                Err(Refusal::None)
            } else {
                self.renew(now)
            };
        }
        let typed = digest(&normalize(typed));
        if crypto::same(typed.as_bytes(), live.hash.as_bytes()) {
            self.live = None;
            return Ok(());
        }
        live.wrong += 1;
        if live.wrong >= WRONG_TRIES {
            self.live = None;
            if !password_set {
                return self.renew(now);
            }
            return Err(Refusal::None);
        }
        Err(Refusal::Wrong)
    }

    fn renew(&mut self, now: Instant) -> Result<(), Refusal> {
        match self.issue(now) {
            Ok(code) => Err(Refusal::Ended(code)),
            Err(_) => Err(Refusal::None),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/auth_setup.rs"]
mod tests;
