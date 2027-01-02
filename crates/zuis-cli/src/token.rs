//! Which client `zuis` is and how it gets a token (@ref CLI-3). The token lives in
//! memory for one run.

use std::fs;
use std::path::PathBuf;

use zuis_api::{AuthStatus, Client, ClientError};

/// The environment, as a function, so that tests do not touch the real one.
pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Where the secret of the client came from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    /// `None` when HOME says nothing: it matters only if the file is read.
    ClientFile(Option<PathBuf>),
    SecretFile(String),
    SecretVariable(Secret),
}

/// Never printed, also not by a failing test.
#[derive(Clone, PartialEq, Eq)]
struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// The client `zuis` is, as far as the environment says. The secret is read
/// only when a token is needed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// `None` when the name is in the client file, which is read later.
    name: Option<String>,
    source: Source,
    /// Where 0.5 kept the client file: said when only that one is there.
    old_file: Option<PathBuf>,
    /// Set by `ZUIS_CLIENT_ID`, not taken from the client file.
    chosen: bool,
    /// Where the token comes from (`ZUIS_CLIENT_ISSUER`).
    issuer: Issuer,
}

/// Who gives the client its token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Issuer {
    Zuisd,
    Oidc,
}

/// Why no token could be had before asking zuisd for one.
#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// Exit 2.
    Usage(String),
    /// The credential was refused, or could not be used: exit 1.
    Refused(String),
}

fn variable(env: Env, name: &str) -> Option<String> {
    env(name).filter(|v| !v.is_empty())
}

/// @ref CLI-3, "Which client". Nothing is read from a disk here.
pub fn identity(env: Env) -> Result<Identity, Problem> {
    let Some(name) = variable(env, "ZUIS_CLIENT_ID") else {
        return Ok(Identity {
            name: None,
            source: Source::ClientFile(client_file(env)?),
            old_file: old_client_file(env),
            chosen: false,
            issuer: Issuer::Zuisd,
        });
    };
    let source = match (
        variable(env, "ZUIS_CLIENT_SECRET_FILE"),
        variable(env, "ZUIS_CLIENT_SECRET"),
    ) {
        (Some(file), None) => Source::SecretFile(file),
        (None, Some(secret)) => Source::SecretVariable(Secret(secret)),
        (Some(_), Some(_)) => {
            return Err(Problem::Usage(
                "ZUIS_CLIENT_SECRET_FILE and ZUIS_CLIENT_SECRET are both set: use one".into(),
            ));
        }
        (None, None) => {
            return Err(Problem::Usage(format!(
                "ZUIS_CLIENT_ID is {name}, but neither ZUIS_CLIENT_SECRET_FILE nor \
                 ZUIS_CLIENT_SECRET is set"
            )));
        }
    };
    let issuer = match variable(env, "ZUIS_CLIENT_ISSUER").as_deref() {
        None | Some("zuisd") => Issuer::Zuisd,
        Some("oidc") => Issuer::Oidc,
        Some(other) => {
            return Err(Problem::Usage(format!(
                "ZUIS_CLIENT_ISSUER is {other}: it must be zuisd or oidc"
            )));
        }
    };
    Ok(Identity {
        name: Some(name),
        source,
        old_file: None,
        chosen: true,
        issuer,
    })
}

/// `$ZUIS_HOME/node/state/client`, by default under `~/.zuis`. A relative
/// `ZUIS_HOME` is exit 2.
pub(crate) fn client_file(env: Env) -> Result<Option<PathBuf>, Problem> {
    let home = match (variable(env, "ZUIS_HOME"), variable(env, "HOME")) {
        (Some(home), _) if home.starts_with('/') => PathBuf::from(home),
        (Some(home), _) => {
            return Err(Problem::Usage(format!(
                "ZUIS_HOME is {home}: it must be an absolute path"
            )));
        }
        (_, Some(home)) if home.starts_with('/') => PathBuf::from(home).join(".zuis"),
        _ => return Ok(None),
    };
    Ok(Some(home.join("node/state/client")))
}

/// `$XDG_CONFIG_HOME/zuis/client`, by default under `~/.config`: where 0.5
/// kept it.
fn old_client_file(env: Env) -> Option<PathBuf> {
    let config = match (variable(env, "XDG_CONFIG_HOME"), variable(env, "HOME")) {
        (Some(config), _) if config.starts_with('/') => PathBuf::from(config),
        (_, Some(home)) if home.starts_with('/') => PathBuf::from(home).join(".config"),
        _ => return None,
    };
    Some(config.join("zuis/client"))
}

impl Identity {
    /// For messages: the client and where its secret comes from.
    pub fn describe(&self) -> String {
        let name = self
            .name()
            .unwrap_or_else(|| "the client of the client file".into());
        let issuer = match (self.chosen, self.issuer) {
            (false, _) => "",
            (true, Issuer::Zuisd) => ", issuer zuisd",
            (true, Issuer::Oidc) => ", issuer oidc",
        };
        match &self.source {
            Source::ClientFile(Some(path)) => {
                format!("{name} (secret from {}{issuer})", path.display())
            }
            Source::ClientFile(None) => format!("{name} (secret from the client file)"),
            Source::SecretFile(file) => {
                format!("{name} (secret from ZUIS_CLIENT_SECRET_FILE {file}{issuer})")
            }
            Source::SecretVariable(_) => {
                format!("{name} (secret from ZUIS_CLIENT_SECRET{issuer})")
            }
        }
    }

    /// Said when the credential did not work: how to use the client file.
    pub fn unset_hint(&self) -> Option<&'static str> {
        self.chosen.then_some(
            "hint: to use the client file instead, unset ZUIS_CLIENT_ID, \
             ZUIS_CLIENT_SECRET and ZUIS_CLIENT_SECRET_FILE",
        )
    }

    /// The name, from the client file when the environment gave none. A client
    /// file that cannot be read is `None`.
    pub fn name(&self) -> Option<String> {
        match &self.name {
            Some(name) => Some(name.clone()),
            None => self.read().ok().map(|(name, _)| name),
        }
    }

    pub fn warning(&self) -> Option<&'static str> {
        matches!(self.source, Source::SecretVariable(_)).then_some(
            "warning: ZUIS_CLIENT_SECRET puts the secret in the environment; \
             a file in ZUIS_CLIENT_SECRET_FILE is safer",
        )
    }

    /// The name and the secret.
    fn read(&self) -> Result<(String, String), Problem> {
        match &self.source {
            Source::SecretFile(path) => {
                let secret = fs::read_to_string(path).map_err(|e| {
                    Problem::Usage(format!("cannot read ZUIS_CLIENT_SECRET_FILE {path}: {e}"))
                })?;
                let secret = secret.trim_end_matches(['\n', '\r']).to_owned();
                if secret.is_empty() {
                    return Err(Problem::Usage(format!("{path} holds no secret")));
                }
                Ok((self.name.clone().unwrap_or_default(), secret))
            }
            Source::SecretVariable(Secret(secret)) => {
                Ok((self.name.clone().unwrap_or_default(), secret.clone()))
            }
            Source::ClientFile(None) => Err(Problem::Usage(
                "cannot tell where the client file is, since HOME is not set; \
                 set ZUIS_CLIENT_ID and ZUIS_CLIENT_SECRET_FILE"
                    .into(),
            )),
            Source::ClientFile(Some(path)) => {
                let text = fs::read_to_string(path).map_err(|e| {
                    if let Some(old) = self
                        .old_file
                        .as_ref()
                        .filter(|old| e.kind() == std::io::ErrorKind::NotFound && old.is_file())
                    {
                        return Problem::Usage(format!(
                            "there is no client file at {}, but the one of 0.5 is at {}: start \
                             zuisd 0.6 once, which moves it",
                            path.display(),
                            old.display()
                        ));
                    }
                    Problem::Usage(format!(
                        "cannot read the client file {}: {e}; run zuis on the machine of zuisd, \
                         or set ZUIS_CLIENT_ID and ZUIS_CLIENT_SECRET_FILE",
                        path.display()
                    ))
                })?;
                parse_client_file(&text).ok_or_else(|| {
                    Problem::Usage(format!(
                        "the client file {} has no client_id and client_secret",
                        path.display()
                    ))
                })
            }
        }
    }
}

/// Two lines: `client_id=<name>` and `client_secret=<secret>`.
fn parse_client_file(text: &str) -> Option<(String, String)> {
    let (mut name, mut secret) = (None, None);
    for line in text.lines() {
        match line.split_once('=') {
            Some(("client_id", value)) => name = Some(value.to_owned()),
            Some(("client_secret", value)) => secret = Some(value.to_owned()),
            _ => {}
        }
    }
    name.zip(secret)
        .filter(|(n, s)| !n.is_empty() && !s.is_empty())
}

/// @ref CLI-3, "Getting it": a token, or none when auth is off.
pub async fn get(identity: &Identity, status: &AuthStatus) -> Result<Option<String>, Failed> {
    if !status.auth {
        return Ok(None);
    }
    let (name, secret) = identity.read().map_err(Failed::Problem)?;
    if identity.issuer == Issuer::Oidc {
        // The identity provider's token URL, with the audience zuis wants.
        let Some(oidc) = &status.oidc else {
            return Err(Failed::Issuer(ClientError::Issuer(
                "zuisd does not know it: OIDC is off there, or the provider has not answered yet"
                    .into(),
            )));
        };
        return Client::fetch_token_for(&oidc.token_url, &name, &secret, Some(&oidc.audience))
            .await
            .map(Some)
            .map_err(Failed::Issuer);
    }
    let Some(url) = status.token_url.as_deref() else {
        return Err(Failed::Problem(Problem::Refused(
            "zuisd has auth on but names no token URL".into(),
        )));
    };
    Client::fetch_token(url, &name, &secret)
        .await
        .map(Some)
        .map_err(Failed::Issuer)
}

#[derive(Debug)]
pub enum Failed {
    Problem(Problem),
    /// The token URL did not give a token.
    Issuer(ClientError),
}

#[cfg(test)]
#[path = "../tests/unit/token.rs"]
mod tests;
