//! The instance password (SERVER-5): argon2id, 12 characters to 1024 bytes.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};

use super::crypto;

pub const MIN_CHARS: usize = 12;
pub const MAX_BYTES: usize = 1024;

/// Why a password is not accepted.
pub fn check(password: &str) -> Result<(), String> {
    if password.len() > MAX_BYTES {
        return Err(format!("the password is at most {MAX_BYTES} bytes"));
    }
    if password.chars().count() < MIN_CHARS {
        return Err(format!("the password is at least {MIN_CHARS} characters"));
    }
    Ok(())
}

fn hasher() -> Argon2<'static> {
    // The crate's own defaults, the ones its authors recommend: 19 MiB, 2 passes.
    Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::default())
}

/// The PHC string of `password`, with a salt of its own.
pub fn hash(password: &str) -> Result<String, String> {
    let salt = crypto::random(16).map_err(|e| format!("no random bytes: {e}"))?;
    let salt = SaltString::encode_b64(&salt).map_err(|e| e.to_string())?;
    hasher()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

/// Whether `password` is the one `stored` was made from. A hash that cannot be
/// read is not a match.
pub fn verify(stored: &str, password: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|parsed| {
        hasher()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t40_the_length_rules_count_characters_at_the_bottom_and_bytes_at_the_top() {
        assert!(check("elevenchars").is_err());
        assert!(check("twelve chars").is_ok());
        // Twelve characters of two bytes each.
        assert!(check(&"é".repeat(12)).is_ok());
        assert!(check(&"é".repeat(11)).is_err());
        assert!(check(&"a".repeat(1024)).is_ok());
        assert!(check(&"a".repeat(1025)).is_err());
        assert!(check(&"é".repeat(513)).is_err(), "1026 bytes");
    }

    #[test]
    fn t40_a_hash_is_argon2id_salted_and_checks_only_its_password() {
        let one = hash("correct horse battery").expect("hash");
        let two = hash("correct horse battery").expect("hash");
        assert!(one.starts_with("$argon2id$"), "{one}");
        assert_ne!(one, two, "each hash has its own salt");
        assert!(verify(&one, "correct horse battery"));
        assert!(!verify(&one, "correct horse batterY"));
        assert!(!verify("not a hash", "correct horse battery"));
        assert!(!verify("", ""));
    }
}
