use zuis_server::auth::crypto::{base64url, hmac_sha256, unbase64};
use zuis_server::auth::jwt::*;

const KEY: &[u8] = b"0123456789abcdef0123456789abcdef";

fn claims() -> Claims {
    Claims::new("local", 3, 1_000, "id".into())
}

/// A token with `header` and `claims` as given, signed with `key`.
fn forged(key: &[u8], header: &str, claims: &str) -> String {
    let signing = format!(
        "{}.{}",
        base64url(header.as_bytes()),
        base64url(claims.as_bytes())
    );
    format!(
        "{signing}.{}",
        base64url(&hmac_sha256(key, signing.as_bytes()))
    )
}

fn body(c: &Claims) -> String {
    serde_json::to_string(c).unwrap()
}

#[test]
fn a_token_of_ours_verifies_with_its_claims() {
    let token = sign(KEY, &claims());
    assert_eq!(verify(KEY, &token, 1_000), Some(claims()));
    assert_eq!(claims().exp, 1_900);
    let header = token.split('.').next().unwrap();
    assert_eq!(
        unbase64(header).unwrap(),
        br#"{"alg":"HS256","typ":"at+jwt"}"#
    );
}

#[test]
fn it_ends_at_exp_and_not_before() {
    let token = sign(KEY, &claims());
    assert!(verify(KEY, &token, 1_899).is_some());
    assert!(verify(KEY, &token, 1_900).is_none());
}

// @proves api.one-checker
#[test]
fn every_other_token_is_refused() {
    let good = body(&claims());
    let hs = r#"{"alg":"HS256","typ":"at+jwt"}"#;
    assert!(
        verify(KEY, &forged(KEY, hs, &good), 1_000).is_some(),
        "the control"
    );
    // Another key.
    assert!(
        verify(
            KEY,
            &forged(b"another key of the same size.....", hs, &good),
            1_000
        )
        .is_none()
    );
    // Another algorithm or type, even when signed with the key.
    for header in [
        r#"{"alg":"none","typ":"at+jwt"}"#,
        r#"{"alg":"HS512","typ":"at+jwt"}"#,
        r#"{"alg":"HS256","typ":"JWT"}"#,
        r#"{"alg":"HS256"}"#,
    ] {
        assert!(
            verify(KEY, &forged(KEY, header, &good), 1_000).is_none(),
            "{header}"
        );
    }
    // Another issuer or audience.
    for (from, to) in [("\"zuisd\"", "\"other\""), ("\"zuis\"", "\"other\"")] {
        let claims = good.replace(from, to);
        assert!(
            verify(KEY, &forged(KEY, hs, &claims), 1_000).is_none(),
            "{claims}"
        );
    }
    // A changed claim under the old signature, the signature cut off, junk.
    let token = sign(KEY, &claims());
    let mut parts: Vec<_> = token.split('.').map(str::to_owned).collect();
    parts[1] = base64url(good.replace("\"gen\":3", "\"gen\":9").as_bytes());
    assert!(verify(KEY, &parts.join("."), 1_000).is_none());
    let without = token.rsplit_once('.').unwrap().0;
    assert!(verify(KEY, without, 1_000).is_none());
    assert!(verify(KEY, &format!("{token}.x"), 1_000).is_none());
    assert!(verify(KEY, "", 1_000).is_none());
}
