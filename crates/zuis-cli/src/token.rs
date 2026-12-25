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

/// CLI-3, "Which client". Nothing is read from a disk here.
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
fn client_file(env: Env) -> Result<Option<PathBuf>, Problem> {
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

/// CLI-3, "Getting it": a token, or none when auth is off.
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
            Source::ClientFile(Some(PathBuf::from("/h/.zuis/node/state/client")))
        );
        // XDG_CONFIG_HOME no longer places it (it is where 0.5 kept it).
        let found = identity(&env(&[("HOME", "/h"), ("XDG_CONFIG_HOME", "/x")])).expect("identity");
        assert_eq!(
            found.source,
            Source::ClientFile(Some(PathBuf::from("/h/.zuis/node/state/client")))
        );
        let found = identity(&env(&[("HOME", "/h"), ("ZUIS_HOME", "/z")])).expect("identity");
        assert_eq!(
            found.source,
            Source::ClientFile(Some(PathBuf::from("/z/node/state/client")))
        );
        // A relative ZUIS_HOME is exit 2, naming the variable.
        let said = usage(&[("HOME", "/h"), ("ZUIS_HOME", "rel")]);
        assert!(said.contains("ZUIS_HOME"), "{said}");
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
    fn t20_the_issuer_is_zuisd_or_oidc_and_nothing_else() {
        let with = |issuer| {
            usage(&[
                ("ZUIS_CLIENT_ID", "ci"),
                ("ZUIS_CLIENT_SECRET", "s"),
                ("ZUIS_CLIENT_ISSUER", issuer),
            ])
        };
        assert!(with("kerberos").contains("must be zuisd or oidc"));
        let set = [
            ("ZUIS_CLIENT_ID", "ci"),
            ("ZUIS_CLIENT_SECRET", "s"),
            ("ZUIS_CLIENT_ISSUER", "zuisd"),
        ];
        assert!(identity(&env(&set)).is_ok());
        let oidc = [
            ("ZUIS_CLIENT_ID", "ci"),
            ("ZUIS_CLIENT_SECRET", "s"),
            ("ZUIS_CLIENT_ISSUER", "oidc"),
        ];
        let who = identity(&env(&oidc)).expect("oidc is supported");
        assert!(who.describe().contains("issuer oidc"), "{}", who.describe());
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
        assert!(file.describe().contains("/h/.zuis/node/state/client"));
    }

    /// A provider that answers one request: `(status line, body)`. It hands back
    /// the request it got.
    async fn provider(
        status: &'static str,
        body: &'static str,
    ) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                seen.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&seen).into_owned();
                if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                    let want = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length: ")
                                .map(str::to_owned)
                        })
                        .and_then(|n| n.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if rest.len() >= want {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let answer = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(answer.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&seen).into_owned()
        });
        (url, task)
    }

    fn oidc_identity() -> Identity {
        identity(&env(&[
            ("ZUIS_CLIENT_ID", "ci bot"),
            ("ZUIS_CLIENT_SECRET", "s&cret"),
            ("ZUIS_CLIENT_ISSUER", "oidc"),
        ]))
        .expect("identity")
    }

    fn status(token_url: Option<String>) -> AuthStatus {
        AuthStatus {
            auth: true,
            ways: vec!["oidc".into()],
            // zuisd's own token URL is not used with the issuer oidc.
            token_url: Some("http://127.0.0.1:1/v1/auth/token".into()),
            oidc: token_url.map(|token_url| zuis_api::OidcStatus {
                token_url,
                audience: "zuis api".into(),
            }),
        }
    }

    #[tokio::test]
    async fn t22_the_token_comes_from_the_provider_with_the_audience() {
        let (url, task) = provider(
            "200 OK",
            r#"{"access_token":"idp-token","token_type":"Bearer"}"#,
        )
        .await;
        let got = get(&oidc_identity(), &status(Some(url)))
            .await
            .expect("token");
        assert_eq!(got.as_deref(), Some("idp-token"));
        let request = task.await.unwrap();
        // The client in Basic auth, form-encoded: "ci+bot:s%26cret".
        let basic = "Y2krYm90OnMlMjZjcmV0";
        assert!(
            request
                .to_ascii_lowercase()
                .contains(&format!("authorization: basic {basic}").to_ascii_lowercase()),
            "{request}"
        );
        assert!(
            request.ends_with("grant_type=client_credentials&audience=zuis+api"),
            "{request}"
        );
    }

    #[tokio::test]
    async fn t22_a_provider_that_refuses_the_client_is_a_refusal_with_its_error() {
        let (url, _task) = provider(
            "401 Unauthorized",
            r#"{"error":"invalid_client","error_description":"Client authentication failed"}"#,
        )
        .await;
        match get(&oidc_identity(), &status(Some(url))).await {
            Err(Failed::Issuer(ClientError::Api { status, error, .. })) => {
                assert_eq!((status, error.code.as_str()), (401, "invalid_client"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn t22_a_provider_that_is_down_or_unknown_is_an_issuer_problem() {
        let gone = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            format!("http://{}/token", l.local_addr().unwrap())
        };
        for status in [status(Some(gone)), status(None)] {
            match get(&oidc_identity(), &status).await {
                Err(Failed::Issuer(ClientError::Issuer(_))) => {}
                other => panic!("{other:?}"),
            }
        }
        // A server error of the provider is no refusal of the client.
        let (url, _task) = provider("503 Service Unavailable", "{}").await;
        assert!(matches!(
            get(&oidc_identity(), &status(Some(url))).await,
            Err(Failed::Issuer(ClientError::Issuer(_)))
        ));
    }
}
