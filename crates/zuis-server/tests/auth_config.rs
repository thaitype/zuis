use zuis_server::auth::config::*;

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
    let url = run(&[("ZUIS_PUBLIC_URL", "https://z.example.com:8443/")], OPEN)
        .unwrap()
        .config
        .public_url
        .unwrap();
    assert_eq!(url.text, "https://z.example.com:8443");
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
