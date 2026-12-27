//! The auth variables, read once at start (@ref SERVER-9). Everything that stops
//! zuisd or makes it warn is decided here, from the variables and the listen
//! address, so each rule is tested without a server.

use std::fmt;
use std::net::{IpAddr, SocketAddr};

/// The variables that are not `ZUIS_AUTH_*` and that zuisd reads.
const PUBLIC_URL: &str = "ZUIS_PUBLIC_URL";
const AUTH: &str = "ZUIS_AUTH";
const KNOWN: [&str; 7] = [
    "ZUIS_AUTH_LOCAL",
    "ZUIS_AUTH_OIDC_ISSUER",
    "ZUIS_AUTH_OIDC_CLIENT_ID",
    "ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE",
    "ZUIS_AUTH_OIDC_CLIENT_SECRET",
    "ZUIS_AUTH_OIDC_AUDIENCE",
    "ZUIS_AUTH_ALLOW_INSECURE_HTTP",
];
const OIDC: [&str; 5] = [
    "ZUIS_AUTH_OIDC_CLIENT_ID",
    "ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE",
    "ZUIS_AUTH_OIDC_CLIENT_SECRET",
    "ZUIS_AUTH_OIDC_AUDIENCE",
    "ZUIS_AUTH_OIDC_ISSUER",
];

/// A start that is refused, naming the variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub variable: String,
    pub reason: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.variable, self.reason)
    }
}

impl std::error::Error for ConfigError {}

fn refuse<T>(variable: &str, reason: impl Into<String>) -> Result<T, ConfigError> {
    Err(ConfigError {
        variable: variable.into(),
        reason: reason.into(),
    })
}

/// Where zuisd's public address is: the base of redirects, and an `Origin` that
/// counts as zuisd's own. It plays no part in the `Host` rule (@ref SERVER-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicUrl {
    pub text: String,
}

/// Where the secret of the OIDC client is: a file, or, with a warning, a variable.
#[derive(Clone, PartialEq, Eq)]
pub enum SecretSource {
    File(String),
    Plain(String),
}

impl fmt::Debug for SecretSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(f, "File({path:?})"),
            Self::Plain(_) => f.write_str("Plain(..)"),
        }
    }
}

/// The login and token checks against an identity provider (@ref SERVER-7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub audience: String,
    pub secret: SecretSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthConfig {
    /// `false` when `ZUIS_AUTH=false`.
    pub enabled: bool,
    pub public_url: Option<PublicUrl>,
    pub allow_insecure_http: bool,
    /// `false` when `ZUIS_AUTH_LOCAL=false`: no password and no tokens of zuisd.
    pub local: bool,
    pub oidc: Option<OidcConfig>,
    /// The names of the `ZUIS_AUTH_*` variables that were set but are ignored
    /// because auth is off.
    pub ignored: Vec<String>,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            public_url: None,
            allow_insecure_http: false,
            local: true,
            oidc: None,
            ignored: Vec::new(),
        }
    }
}

fn boolean(name: &str, value: &str) -> Result<bool, ConfigError> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => refuse(name, format!("must be true or false, not {value:?}")),
    }
}

/// Splits `scheme://authority[path]` and says what the URL holds beyond the
/// authority. Only what zuisd needs: no userinfo, query or fragment.
pub(crate) struct Parts<'a> {
    pub scheme: &'a str,
    pub host: &'a str,
    port: Option<u16>,
    /// A path other than none or `/`, a query or a fragment.
    more: bool,
}

pub(crate) fn parts(url: &str) -> Option<Parts<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if authority.is_empty() || authority.contains('@') || url.chars().any(char::is_whitespace) {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, Some(port.parse().ok()?)),
        _ => (authority, None),
    };
    let bare = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    if bare.is_empty() || bare.contains(['[', ']']) {
        return None;
    }
    Some(Parts {
        scheme,
        host,
        port,
        more: !(tail.is_empty() || tail == "/"),
    })
}

pub(crate) fn loopback_host(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost")
        || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn public_url(value: &str, insecure: bool) -> Result<PublicUrl, ConfigError> {
    let bad = |why: &str| refuse(PUBLIC_URL, format!("{why}: {value:?}"));
    let Some(p) = parts(value) else {
        return bad("must look like https://zuis.example.com");
    };
    if !matches!(p.scheme, "http" | "https") {
        return bad("must start with https://");
    }
    if p.more {
        return bad("must have no path, query or fragment");
    }
    if p.scheme == "http" && !insecure {
        return bad("must be https (ZUIS_AUTH_ALLOW_INSECURE_HTTP=true allows http)");
    }
    let text = match p.port {
        Some(port) => format!("{}://{}:{port}", p.scheme, p.host.to_ascii_lowercase()),
        None => format!("{}://{}", p.scheme, p.host.to_ascii_lowercase()),
    };
    Ok(PublicUrl { text })
}

/// What the variables say, and what to tell the user about them.
#[derive(Debug, Clone)]
pub struct Parsed {
    pub config: AuthConfig,
    pub warnings: Vec<String>,
}

/// Reads the variables. `vars` is every variable of the process whose name
/// starts with `ZUIS_`; `listen` is the address zuisd will serve on.
pub fn parse(
    vars: impl IntoIterator<Item = (String, String)>,
    listen: SocketAddr,
) -> Result<Parsed, ConfigError> {
    let vars: Vec<(String, String)> = vars.into_iter().collect();
    let get = |name: &str| {
        vars.iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    // An unknown name is a typo that would leave auth weaker than meant.
    for (name, _) in &vars {
        if name.starts_with("ZUIS_AUTH_") && !KNOWN.contains(&name.as_str()) {
            return refuse(name, "is not a variable of zuisd");
        }
    }
    let enabled = get(AUTH).map_or(Ok(true), |v| boolean(AUTH, v))?;
    let insecure = get("ZUIS_AUTH_ALLOW_INSECURE_HTTP")
        .map_or(Ok(false), |v| boolean("ZUIS_AUTH_ALLOW_INSECURE_HTTP", v))?;
    let public = get(PUBLIC_URL)
        .map(|v| public_url(v, insecure))
        .transpose()?;
    let mut warnings = Vec::new();
    let mut ignored = Vec::new();
    let mut local = true;
    let mut oidc_config = None;
    if !enabled {
        if !listen.ip().is_loopback() {
            return refuse(
                AUTH,
                format!(
                    "false is allowed only on a loopback address, and zuisd listens on {listen}"
                ),
            );
        }
        ignored = vars
            .iter()
            .map(|(k, _)| k.clone())
            .filter(|k| k.starts_with("ZUIS_AUTH_"))
            .collect();
        ignored.sort();
        let mut warning =
            String::from("auth is off: every route is open to any process on this machine");
        if !ignored.is_empty() {
            warning.push_str(&format!("; ignoring {}", ignored.join(", ")));
        }
        warnings.push(warning);
    } else {
        local = get("ZUIS_AUTH_LOCAL").map_or(Ok(true), |v| boolean("ZUIS_AUTH_LOCAL", v))?;
        let issuer = get("ZUIS_AUTH_OIDC_ISSUER");
        match issuer {
            None => {
                if let Some(name) = OIDC.iter().find(|n| get(n).is_some()) {
                    return refuse(name, "needs ZUIS_AUTH_OIDC_ISSUER");
                }
                if !local {
                    return refuse(
                        "ZUIS_AUTH_LOCAL",
                        "false needs OIDC: set ZUIS_AUTH_OIDC_ISSUER",
                    );
                }
            }
            Some(issuer) => {
                oidc_config = Some(oidc(issuer, &get, public.is_some(), &mut warnings)?);
            }
        }
    }
    if insecure {
        warnings.push(
            "ZUIS_AUTH_ALLOW_INSECURE_HTTP is on: the session cookie goes without Secure".into(),
        );
    }
    if !listen.ip().is_loopback() && public.is_none() && !insecure {
        warnings.push(format!(
            "listening on {listen}, which is not a loopback address, with neither \
             ZUIS_PUBLIC_URL nor ZUIS_AUTH_ALLOW_INSECURE_HTTP: put an HTTPS proxy in front"
        ));
    }
    Ok(Parsed {
        config: AuthConfig {
            enabled,
            public_url: public,
            allow_insecure_http: insecure,
            local,
            oidc: oidc_config,
            ignored,
        },
        warnings,
    })
}

/// The OIDC variables, checked as @ref SERVER-9 says.
fn oidc<'a>(
    issuer: &str,
    get: &impl Fn(&str) -> Option<&'a str>,
    has_public_url: bool,
    warnings: &mut Vec<String>,
) -> Result<OidcConfig, ConfigError> {
    const NAME: &str = "ZUIS_AUTH_OIDC_ISSUER";
    // An issuer may have a path (a realm).
    let ok = parts(issuer).is_some_and(|p| {
        (p.scheme == "https" || (p.scheme == "http" && loopback_host(p.host)))
            && !issuer.contains(['?', '#'])
    });
    if !ok {
        return refuse(
            NAME,
            "must be https, or http on a loopback address, with no query",
        );
    }
    for name in ["ZUIS_AUTH_OIDC_CLIENT_ID", "ZUIS_AUTH_OIDC_AUDIENCE"] {
        if get(name).is_none_or(str::is_empty) {
            return refuse(name, "is needed with ZUIS_AUTH_OIDC_ISSUER");
        }
    }
    // The audience of the access tokens is what tells them from ID tokens, whose
    // audience is the client: the two must differ.
    if get("ZUIS_AUTH_OIDC_CLIENT_ID") == get("ZUIS_AUTH_OIDC_AUDIENCE") {
        return refuse(
            "ZUIS_AUTH_OIDC_AUDIENCE",
            "must not be the same as ZUIS_AUTH_OIDC_CLIENT_ID: an ID token would then pass for an access token",
        );
    }
    if !has_public_url {
        return refuse(
            PUBLIC_URL,
            "is needed with ZUIS_AUTH_OIDC_ISSUER: the login returns to it",
        );
    }
    let secret = match (
        get("ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE"),
        get("ZUIS_AUTH_OIDC_CLIENT_SECRET"),
    ) {
        (None, None) => {
            return refuse(
                "ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE",
                "or ZUIS_AUTH_OIDC_CLIENT_SECRET is needed with ZUIS_AUTH_OIDC_ISSUER",
            );
        }
        (Some(_), Some(_)) => {
            return refuse(
                "ZUIS_AUTH_OIDC_CLIENT_SECRET",
                "and ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE are both set: use one",
            );
        }
        (None, Some(plain)) => {
            warnings.push(
                "ZUIS_AUTH_OIDC_CLIENT_SECRET holds a secret in a plain variable: \
                 use ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE"
                    .into(),
            );
            SecretSource::Plain(plain.to_owned())
        }
        (Some(file), None) => SecretSource::File(file.to_owned()),
    };
    Ok(OidcConfig {
        issuer: issuer.to_owned(),
        client_id: get("ZUIS_AUTH_OIDC_CLIENT_ID")
            .unwrap_or_default()
            .to_owned(),
        audience: get("ZUIS_AUTH_OIDC_AUDIENCE")
            .unwrap_or_default()
            .to_owned(),
        secret,
    })
}
