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
fn t20_an_empty_id_or_an_empty_secret_is_no_client_file() {
    assert_eq!(parse_client_file("client_id=\nclient_secret=x\n"), None);
    assert_eq!(parse_client_file("client_id=local\nclient_secret=\n"), None);
    assert_eq!(parse_client_file("client_id=\nclient_secret=\n"), None);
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
