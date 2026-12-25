//! The setup code (SERVER-5): 8 characters of Crockford base32, kept in memory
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
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn t41_a_code_is_eight_crockford_characters() {
        let mut setup = Setup::default();
        let code = setup.issue(Instant::now()).expect("code");
        assert_eq!(code.len(), LENGTH);
        assert!(code.bytes().all(|b| ALPHABET.contains(&b)), "{code}");
        assert!(!code.contains(['I', 'L', 'O', 'U']));
    }

    #[test]
    fn t41_typing_is_forgiven_the_way_crockford_says() {
        assert_eq!(normalize("ab-cd 0o1iL"), "ABCD00111");
        let mut setup = Setup::default();
        let t = Instant::now();
        let code = setup.issue(t).expect("code");
        let typed = format!("{}-{}", code[..4].to_lowercase(), &code[4..]);
        assert_eq!(setup.take(&typed, t, false), Ok(()));
    }

    #[test]
    fn t41_a_code_works_once() {
        let mut setup = Setup::default();
        let t = Instant::now();
        let code = setup.issue(t).expect("code");
        assert_eq!(setup.take(&code, t, false), Ok(()));
        assert!(!setup.is_live(t));
        assert_eq!(setup.take(&code, t, true), Err(Refusal::None));
    }

    #[test]
    fn t41_a_code_ends_after_thirty_minutes() {
        let mut setup = Setup::default();
        let t = Instant::now();
        let code = setup.issue(t).expect("code");
        assert!(setup.is_live(t + secs(29 * 60 + 59)));
        let late = t + secs(30 * 60);
        assert!(!setup.is_live(late));
        // No password yet: a new code is made and handed to the caller to print.
        let Err(Refusal::Ended(fresh)) = setup.take(&code, late, false) else {
            panic!("expected a new code");
        };
        assert_ne!(fresh, code);
        assert_eq!(setup.take(&fresh, late, false), Ok(()));
    }

    #[test]
    fn t41_five_wrong_tries_void_the_code_even_for_the_right_one_after() {
        let mut setup = Setup::default();
        let t = Instant::now();
        let code = setup.issue(t).expect("code");
        for _ in 0..4 {
            assert_eq!(setup.take("WRONG000", t, false), Err(Refusal::Wrong));
        }
        let Err(Refusal::Ended(fresh)) = setup.take("WRONG000", t, false) else {
            panic!("the fifth wrong try voids the code");
        };
        assert_eq!(setup.take(&code, t, false), Err(Refusal::Wrong));
        assert_eq!(setup.take(&fresh, t, false), Ok(()));
    }

    #[test]
    fn t41_with_a_password_set_a_void_code_is_not_replaced() {
        let mut setup = Setup::default();
        let t = Instant::now();
        setup.issue(t).expect("code");
        for _ in 0..4 {
            assert_eq!(setup.take("WRONG000", t, true), Err(Refusal::Wrong));
        }
        assert_eq!(setup.take("WRONG000", t, true), Err(Refusal::None));
        assert!(!setup.is_live(t));
    }

    #[test]
    fn t41_a_code_that_was_never_made_is_none() {
        let mut setup = Setup::default();
        assert_eq!(
            setup.take("ABCDEFGH", Instant::now(), true),
            Err(Refusal::None)
        );
    }
}
