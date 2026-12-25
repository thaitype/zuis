//! Machine clients, by name (SERVER-5). A client is never deleted: it is
//! disabled. A secret is shown once, when the client is made or rotated, and
//! only its sha256 is kept.

use zuis_core::{CoreError, ErrorCode};
use zuis_store::DbError;
use zuis_store::auth::{self as store, Client};

use super::{Auth, LOCAL_CLIENT, crypto, files, internal, lock, unix_now};

/// `[a-z][a-z0-9-]{0,31}`.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn not_found(name: &str) -> CoreError {
    CoreError::new(ErrorCode::ClientNotFound, format!("no client named {name}"))
}

fn secret() -> Result<String, CoreError> {
    crypto::random_text(32).map_err(|e| internal("no random bytes", e))
}

fn stored<T>(result: Result<T, DbError>) -> Result<T, CoreError> {
    result.map_err(|e| internal("cannot use the clients", e))
}

impl Auth {
    /// Drops what was read of a client, so that the next request asks again.
    fn forget(&self, name: &str) {
        if let Some(on) = &self.on {
            lock(&on.clients).remove(name);
        }
    }

    pub async fn clients(&self) -> Result<Vec<Client>, CoreError> {
        stored(store::clients(&*self.db).await)
    }

    /// Makes a client and returns it with its secret, which is not kept.
    pub async fn add_client(&self, name: &str) -> Result<(Client, String), CoreError> {
        if !valid_name(name) {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                "a client name is 1 to 32 characters of [a-z][a-z0-9-]*",
            ));
        }
        let secret = secret()?;
        match store::add_client(&*self.db, name, &secret, unix_now()).await {
            Ok(()) => {}
            Err(DbError::Constraint(_)) => {
                return Err(CoreError::new(
                    ErrorCode::ClientExists,
                    format!("a client named {name} exists"),
                ));
            }
            Err(e) => return Err(internal("cannot add the client", e)),
        }
        let client =
            stored(store::client(&*self.db, name).await)?.ok_or_else(|| not_found(name))?;
        Ok((client, secret))
    }

    /// `local` may be disabled only while another client is enabled or OIDC is
    /// on.
    pub async fn disable_client(&self, name: &str) -> Result<Client, CoreError> {
        if name == LOCAL_CLIENT {
            let others = self.clients().await?;
            let other_way = self.oidc.is_some()
                || others.iter().any(|c| c.name != LOCAL_CLIENT && !c.disabled);
            if !other_way {
                return Err(CoreError::new(
                    ErrorCode::ClientInUse,
                    "local is the only client that is enabled: enable another first",
                ));
            }
        }
        self.set_disabled(name, true).await
    }

    pub async fn enable_client(&self, name: &str) -> Result<Client, CoreError> {
        self.set_disabled(name, false).await
    }

    async fn set_disabled(&self, name: &str, disabled: bool) -> Result<Client, CoreError> {
        if !stored(store::set_client_disabled(&*self.db, name, disabled).await)? {
            return Err(not_found(name));
        }
        self.forget(name);
        stored(store::client(&*self.db, name).await)?.ok_or_else(|| not_found(name))
    }

    /// Gives the client a new secret and adds 1 to its generation, which ends
    /// its tokens. Returns the client and the secret.
    pub async fn rotate_client(&self, name: &str) -> Result<(Client, String), CoreError> {
        let secret = secret()?;
        if stored(store::rotate_client(&*self.db, name, &secret).await)?.is_none() {
            return Err(not_found(name));
        }
        self.forget(name);
        // The file holds the secret of `local` and nothing else does: it is
        // written again, by the same rules as at start. Disabling leaves it.
        if let (LOCAL_CLIENT, Some(home)) = (name, &self.config_home) {
            let notes = files::write_client_file(home, name, &secret).map_err(|e| {
                internal(
                    "local has a new secret that was not saved to the client file: rotate it again",
                    e,
                )
            })?;
            for note in notes {
                eprintln!("zuisd: {note}");
            }
        }
        let client =
            stored(store::client(&*self.db, name).await)?.ok_or_else(|| not_found(name))?;
        Ok((client, secret))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_pattern() {
        let long = format!("a{}", "b".repeat(31));
        for good in ["a", "local", "ci-2", "a-", long.as_str()] {
            assert!(valid_name(good), "{good}");
        }
        let too_long = format!("a{}", "b".repeat(32));
        for bad in [
            "",
            "A",
            "1a",
            "-a",
            "a b",
            "a_b",
            "a.b",
            "é",
            "a\n",
            too_long.as_str(),
        ] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }
}
