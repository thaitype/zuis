//! Which client `zuis` is and how it gets a token (CLI-3). The token lives in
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
    /// Set by `ZUIS_CLIENT_ID`, not taken from the client file.
    chosen: bool,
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

/// CLI-3, "Which client". Nothing is read from a disk here.
pub fn identity(env: Env) -> Result<Identity, Problem> {
    let Some(name) = variable(env, "ZUIS_CLIENT_ID") else {
        return Ok(Identity {
            name: None,
            source: Source::ClientFile(client_file(env)),
            chosen: false,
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
    match variable(env, "ZUIS_CLIENT_ISSUER").as_deref() {
        None | Some("zuisd") => {}
        Some("oidc") => {
            return Err(Problem::Usage(
                "ZUIS_CLIENT_ISSUER=oidc is not supported by this build of zuis yet; \
                 use zuisd, or unset ZUIS_CLIENT_ID, ZUIS_CLIENT_SECRET and \
                 ZUIS_CLIENT_SECRET_FILE to use the client file"
                    .into(),
            ));
        }
        Some(other) => {
            return Err(Problem::Usage(format!(
                "ZUIS_CLIENT_ISSUER is {other}: it must be zuisd or oidc"
            )));
        }
    }
    Ok(Identity {
        name: Some(name),
        source,
        chosen: true,
    })
}

/// `$XDG_CONFIG_HOME/zuis/client`, by default under `~/.config`.
fn client_file(env: Env) -> Option<PathBuf> {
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
        let issuer = if self.chosen { ", issuer zuisd" } else { "" };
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

/// CLI-3, "Getting it": a token, or none when auth is off.
pub async fn get(identity: &Identity, status: &AuthStatus) -> Result<Option<String>, Failed> {
    if !status.auth {
        return Ok(None);
    }
    let (name, secret) = identity.read().map_err(Failed::Problem)?;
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
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    fn usage(pairs: &[(&str, &str)]) -> String {
        match identity(&env(pairs)) {
            Err(Problem::Usage(message)) => message,
            other => panic!("expected a usage problem, got {other:?}"),
        }
    }

    #[test]
    fn t20_without_a_client_id_the_client_file_is_used() {
        let found = identity(&env(&[("HOME", "/h")])).expect("identity");
        assert_eq!(
            found.source,
            Source::ClientFile(Some(PathBuf::from("/h/.config/zuis/client")))
        );
        let found = identity(&env(&[("HOME", "/h"), ("XDG_CONFIG_HOME", "/x")])).expect("identity");
        assert_eq!(
            found.source,
            Source::ClientFile(Some(PathBuf::from("/x/zuis/client")))
        );
        // The issuer is read only with a client id.
        assert!(identity(&env(&[("HOME", "/h"), ("ZUIS_CLIENT_ISSUER", "nonsense")])).is_ok());
        for pairs in [&[][..], &[("HOME", "relative")][..]] {
            let found = identity(&env(pairs)).expect("identity");
            assert_eq!(found.source, Source::ClientFile(None));
            assert!(matches!(found.read(), Err(Problem::Usage(m)) if m.contains("HOME")));
        }
    }

    #[test]
    fn t20_a_client_id_needs_exactly_one_secret() {
        assert!(usage(&[("ZUIS_CLIENT_ID", "ci")]).contains("neither"));
        let both = [
            ("ZUIS_CLIENT_ID", "ci"),
            ("ZUIS_CLIENT_SECRET", "s"),
            ("ZUIS_CLIENT_SECRET_FILE", "/f"),
        ];
        assert!(usage(&both).contains("both set"));
        let one = identity(&env(&[
            ("ZUIS_CLIENT_ID", "ci"),
            ("ZUIS_CLIENT_SECRET", "s"),
        ]));
        assert_eq!(
            one.expect("one").source,
            Source::SecretVariable(Secret("s".into()))
        );
    }

    #[test]
    fn t20_only_the_issuer_zuisd_is_supported() {
        let with = |issuer| {
            usage(&[
                ("ZUIS_CLIENT_ID", "ci"),
                ("ZUIS_CLIENT_SECRET", "s"),
                ("ZUIS_CLIENT_ISSUER", issuer),
            ])
        };
        assert!(with("oidc").contains("not supported"));
        assert!(with("kerberos").contains("must be zuisd or oidc"));
        let set = [
            ("ZUIS_CLIENT_ID", "ci"),
            ("ZUIS_CLIENT_SECRET", "s"),
            ("ZUIS_CLIENT_ISSUER", "zuisd"),
        ];
        assert!(identity(&env(&set)).is_ok());
    }

    #[test]
    fn t20_the_client_file_is_two_lines() {
        let text = "client_id=local\nclient_secret=abc\n";
        assert_eq!(
            parse_client_file(text),
            Some(("local".into(), "abc".into()))
        );
        assert_eq!(parse_client_file("client_id=local\n"), None);
        assert_eq!(parse_client_file("client_id=\nclient_secret=x\n"), None);
    }

    #[test]
    fn t20_a_message_names_the_client_and_where_its_secret_is() {
        let set = identity(&env(&[
            ("ZUIS_CLIENT_ID", "ci"),
            ("ZUIS_CLIENT_SECRET_FILE", "/s"),
        ]));
        let set = set.expect("identity");
        let text = set.describe();
        assert!(
            text.contains("ci") && text.contains("/s") && text.contains("zuisd"),
            "{text}"
        );
        assert!(set.unset_hint().is_some());
        let file = identity(&env(&[("HOME", "/h")])).expect("identity");
        assert!(file.unset_hint().is_none());
        assert!(file.describe().contains("/h/.config/zuis/client"));
    }
}
