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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthConfig {
    /// `false` when `ZUIS_AUTH=false`.
    pub enabled: bool,
    pub public_url: Option<PublicUrl>,
    pub allow_insecure_http: bool,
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
struct Parts<'a> {
    scheme: &'a str,
    host: &'a str,
    port: Option<u16>,
    /// A path other than none or `/`, a query or a fragment.
    more: bool,
}

fn parts(url: &str) -> Option<Parts<'_>> {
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

fn loopback_host(host: &str) -> bool {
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
        let local = get("ZUIS_AUTH_LOCAL").map_or(Ok(true), |v| boolean("ZUIS_AUTH_LOCAL", v))?;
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
            Some(issuer) => oidc(issuer, &get, &mut warnings)?,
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
            ignored,
        },
        warnings,
    })
}

/// The OIDC variables, checked as SERVER-3 says. This build has no OIDC login
/// or token check yet, and zuisd does not start with one asked for and not
/// done.
fn oidc<'a>(
    issuer: &str,
    get: &impl Fn(&str) -> Option<&'a str>,
    warnings: &mut Vec<String>,
) -> Result<(), ConfigError> {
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
    match (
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
        (None, Some(_)) => warnings.push(
            "ZUIS_AUTH_OIDC_CLIENT_SECRET holds a secret in a plain variable: \
             use ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE"
                .into(),
        ),
        _ => {}
    }
    refuse(NAME, "OIDC is not available in this build of zuisd yet")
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
            let e = refused(&vars, LOOPBACK);
            assert_eq!(e.variable, *name, "{e}");
        }
        let both = [&OIDC_SET[..], &[("ZUIS_AUTH_OIDC_CLIENT_SECRET", "s")]].concat();
        assert!(refused(&both, LOOPBACK).reason.contains("both set"));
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
            let e = refused(&vars, LOOPBACK);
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
            let e = refused(&vars, LOOPBACK);
            assert!(e.reason.contains("not available"), "{issuer}: {e}");
        }
    }

    #[test]
    fn a_valid_issuer_is_refused_until_oidc_is_built() {
        let e = refused(&OIDC_SET, LOOPBACK);
        assert_eq!(e.variable, "ZUIS_AUTH_OIDC_ISSUER");
        assert!(e.reason.contains("not available"));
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
            "https://u@z.example.com",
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
