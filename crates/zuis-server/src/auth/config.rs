//! The auth variables, read once at start (SERVER-3). Everything that stops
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

/// Where zuisd's public address is: the part that `Host` and redirects use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicUrl {
    pub text: String,
    /// What a `Host` header holds for this address: the host, and the port only
    /// when the URL names one that is not the scheme's own.
    pub authority: String,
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

/// The login and token checks against an identity provider (SERVER-5).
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
    let own = if p.scheme == "https" { 443 } else { 80 };
    let host = p.host.to_ascii_lowercase();
    let authority = match p.port {
        Some(port) if port != own => format!("{host}:{port}"),
        _ => host,
    };
    let text = match p.port {
        Some(port) => format!("{}://{}:{port}", p.scheme, p.host.to_ascii_lowercase()),
        None => format!("{}://{}", p.scheme, p.host.to_ascii_lowercase()),
    };
    Ok(PublicUrl { text, authority })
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

/// The OIDC variables, checked as SERVER-3 says.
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

#[cfg(test)]
mod tests {
    use super::*;

    const LOOPBACK: &str = "127.0.0.1:7420";
    const OPEN: &str = "0.0.0.0:7420";

    fn run(vars: &[(&str, &str)], listen: &str) -> Result<Parsed, ConfigError> {
        let vars = vars.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        parse(vars, listen.parse().unwrap())
    }

    fn refused(vars: &[(&str, &str)], listen: &str) -> ConfigError {
        run(vars, listen).expect_err("refused")
    }

    const OIDC_SET: [(&str, &str); 4] = [
        ("ZUIS_AUTH_OIDC_ISSUER", "https://idp.example.com/realm"),
        ("ZUIS_AUTH_OIDC_CLIENT_ID", "zuis-web"),
        ("ZUIS_AUTH_OIDC_AUDIENCE", "zuis"),
        ("ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE", "/run/secret"),
    ];

    const PUBLIC: (&str, &str) = ("ZUIS_PUBLIC_URL", "https://zuis.example.com");

    /// The OIDC variables with the public address they need.
    fn with_public(vars: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
        let mut all = vars.to_vec();
        all.push(PUBLIC);
        all
    }

    #[test]
    fn nothing_set_is_auth_on_with_no_warning() {
        let parsed = run(&[], LOOPBACK).unwrap();
        assert_eq!(parsed.config, AuthConfig::default());
        assert!(parsed.warnings.is_empty());
    }

    #[test]
    fn a_bad_value_names_the_variable() {
        for name in [
            "ZUIS_AUTH",
            "ZUIS_AUTH_LOCAL",
            "ZUIS_AUTH_ALLOW_INSECURE_HTTP",
        ] {
            for value in ["", "TRUE", "1", "yes"] {
                assert_eq!(
                    refused(&[(name, value)], LOOPBACK).variable,
                    name,
                    "{value}"
                );
            }
        }
    }

    #[test]
    fn an_unknown_auth_variable_stops_zuisd() {
        let e = refused(&[("ZUIS_AUTH_LOCALL", "false")], LOOPBACK);
        assert_eq!(e.variable, "ZUIS_AUTH_LOCALL");
        // Other ZUIS_ variables are not zuisd's to judge.
        assert!(run(&[("ZUIS_CLIENT_ID", "x"), ("ZUIS_AUTHOR", "x")], LOOPBACK).is_ok());
    }

    #[test]
    fn auth_off_is_for_loopback_only_and_warns_naming_what_it_ignores() {
        for listen in ["127.0.0.1:1", "[::1]:1", "127.5.5.5:1"] {
            let parsed = run(&[("ZUIS_AUTH", "false")], listen).unwrap();
            assert!(!parsed.config.enabled);
            assert_eq!(parsed.warnings.len(), 1, "{listen}");
            assert!(parsed.warnings[0].contains("auth is off"));
        }
        for listen in [OPEN, "192.168.1.5:1", "[::]:1"] {
            let e = refused(&[("ZUIS_AUTH", "false")], listen);
            assert_eq!(e.variable, "ZUIS_AUTH", "{listen}");
        }
        let vars = [
            ("ZUIS_AUTH", "false"),
            ("ZUIS_AUTH_OIDC_CLIENT_SECRET", "s"),
            ("ZUIS_AUTH_LOCAL", "false"),
        ];
        let parsed = run(&vars, LOOPBACK).unwrap();
        assert!(parsed.warnings[0].contains("ZUIS_AUTH_LOCAL, ZUIS_AUTH_OIDC_CLIENT_SECRET"));
    }

    #[test]
    fn local_ways_off_needs_oidc() {
        let e = refused(&[("ZUIS_AUTH_LOCAL", "false")], LOOPBACK);
        assert_eq!(e.variable, "ZUIS_AUTH_LOCAL");
    }

    #[test]
    fn an_oidc_variable_needs_the_issuer_and_the_issuer_needs_the_others() {
        for (name, value) in OIDC_SET.iter().skip(1) {
            let e = refused(&[(name, value)], LOOPBACK);
            assert_eq!(e.variable, *name);
            assert!(e.reason.contains("ZUIS_AUTH_OIDC_ISSUER"));
        }
        for (left_out, (name, _)) in OIDC_SET.iter().enumerate().skip(1) {
            let vars: Vec<_> = OIDC_SET
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != left_out)
                .map(|(_, v)| *v)
                .collect();
            let e = refused(&with_public(&vars), LOOPBACK);
            assert_eq!(e.variable, *name, "{e}");
        }
        let both = [&OIDC_SET[..], &[("ZUIS_AUTH_OIDC_CLIENT_SECRET", "s")]].concat();
        assert!(
            refused(&with_public(&both), LOOPBACK)
                .reason
                .contains("both set")
        );
    }

    #[test]
    fn the_issuer_is_https_or_http_on_loopback() {
        for issuer in [
            "http://idp.example.com",
            "ftp://x",
            "idp.example.com",
            "https://x?a=b",
        ] {
            let mut vars = OIDC_SET.to_vec();
            vars[0].1 = issuer;
            let e = refused(&with_public(&vars), LOOPBACK);
            assert_eq!(e.variable, "ZUIS_AUTH_OIDC_ISSUER", "{issuer}");
            assert!(e.reason.starts_with("must be https"), "{issuer}: {e}");
        }
        for issuer in [
            "http://127.0.0.1:9000/r",
            "http://localhost:9000",
            "http://[::1]:9",
        ] {
            let mut vars = OIDC_SET.to_vec();
            vars[0].1 = issuer;
            let parsed = run(&with_public(&vars), LOOPBACK).expect(issuer);
            assert_eq!(parsed.config.oidc.expect("on").issuer, issuer);
        }
    }

    #[test]
    fn a_valid_oidc_set_turns_oidc_on_and_needs_the_public_address() {
        let parsed = run(&with_public(&OIDC_SET), LOOPBACK).unwrap();
        let oidc = parsed.config.oidc.expect("on");
        assert_eq!(
            (oidc.client_id.as_str(), oidc.audience.as_str()),
            ("zuis-web", "zuis")
        );
        assert_eq!(oidc.secret, SecretSource::File("/run/secret".into()));
        assert!(parsed.config.local);
        assert!(parsed.warnings.is_empty());
        let e = refused(&OIDC_SET, LOOPBACK);
        assert_eq!(e.variable, "ZUIS_PUBLIC_URL");
    }

    #[test]
    fn the_audience_must_not_be_the_client_id() {
        let mut vars = with_public(&OIDC_SET);
        vars[2].1 = "zuis-web";
        let e = refused(&vars, LOOPBACK);
        assert_eq!(e.variable, "ZUIS_AUTH_OIDC_AUDIENCE");
        assert!(e.reason.contains("ZUIS_AUTH_OIDC_CLIENT_ID"));
        // Another audience is fine, also one that only looks alike.
        vars[2].1 = "zuis-web2";
        assert!(run(&vars, LOOPBACK).is_ok());
    }

    #[test]
    fn a_secret_in_a_variable_works_with_a_warning_and_is_not_printed() {
        let mut vars = with_public(&OIDC_SET[..3]);
        vars.push(("ZUIS_AUTH_OIDC_CLIENT_SECRET", "hunter2hunter2"));
        let parsed = run(&vars, LOOPBACK).unwrap();
        assert!(parsed.warnings[0].contains("plain variable"));
        assert!(!format!("{:?}", parsed.config).contains("hunter2"));
    }

    #[test]
    fn the_local_ways_may_be_off_with_oidc() {
        let mut vars = with_public(&OIDC_SET);
        vars.push(("ZUIS_AUTH_LOCAL", "false"));
        assert!(!run(&vars, LOOPBACK).unwrap().config.local);
    }

    #[test]
    fn the_public_url_is_a_bare_https_address() {
        let parsed = run(&[("ZUIS_PUBLIC_URL", "https://Zuis.Example.com")], OPEN).unwrap();
        let url = parsed.config.public_url.unwrap();
        assert_eq!(url.text, "https://zuis.example.com");
        assert_eq!(url.authority, "zuis.example.com");
        let url = run(&[("ZUIS_PUBLIC_URL", "https://z.example.com:8443/")], OPEN)
            .unwrap()
            .config
            .public_url
            .unwrap();
        assert_eq!(url.authority, "z.example.com:8443");
        let url = run(&[("ZUIS_PUBLIC_URL", "https://z.example.com:443")], OPEN)
            .unwrap()
            .config
            .public_url
            .unwrap();
        assert_eq!(url.authority, "z.example.com");
        for bad in [
            "https://z.example.com/zuis",
            "https://z.example.com?x=1",
            "https://z.example.com/#f",
            "z.example.com",
            "ftp://z",
            "https://",
            "https://u@zuis",
            "http://z.example.com",
        ] {
            let e = refused(&[("ZUIS_PUBLIC_URL", bad)], OPEN);
            assert_eq!(e.variable, "ZUIS_PUBLIC_URL", "{bad}");
        }
        let both = [
            ("ZUIS_PUBLIC_URL", "http://z.example.com"),
            ("ZUIS_AUTH_ALLOW_INSECURE_HTTP", "true"),
        ];
        assert!(run(&both, OPEN).is_ok(), "http with the opt-in");
    }

    #[test]
    fn it_warns_for_the_insecure_opt_in_and_an_open_address_with_no_public_url() {
        let w = run(&[("ZUIS_AUTH_ALLOW_INSECURE_HTTP", "true")], LOOPBACK)
            .unwrap()
            .warnings;
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("ZUIS_AUTH_ALLOW_INSECURE_HTTP"));
        let w = run(&[], OPEN).unwrap().warnings;
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("ZUIS_PUBLIC_URL"), "{w:?}");
        assert!(
            run(&[("ZUIS_PUBLIC_URL", "https://z.example.com")], OPEN)
                .unwrap()
                .warnings
                .is_empty()
        );
        assert!(
            run(&[("ZUIS_AUTH_ALLOW_INSECURE_HTTP", "true")], OPEN)
                .unwrap()
                .warnings
                .len()
                == 1
        );
    }
}
