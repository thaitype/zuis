use super::*;

use serde_json::json;

fn document(issuer: &str, extra: Value) -> Value {
    let mut d = json!({
        "issuer": issuer,
        "authorization_endpoint": "https://idp.example/auth",
        "token_endpoint": "https://idp.example/token",
        "jwks_uri": "https://idp.example/jwks",
    });
    for (k, v) in extra.as_object().into_iter().flatten() {
        d[k] = v.clone();
    }
    d
}

#[test]
fn t53_the_discovery_document_is_for_this_issuer_to_the_letter() {
    let ok = discovery_of(
        &document("https://idp.example", json!({})),
        "https://idp.example",
    );
    assert_eq!(ok.unwrap().token_endpoint, "https://idp.example/token");
    for issuer in [
        "https://idp.example/",
        "https://IDP.example",
        "https://other.example",
        "",
    ] {
        let d = document(issuer, json!({}));
        assert!(discovery_of(&d, "https://idp.example").is_err(), "{issuer}");
    }
    assert!(discovery_of(&json!({}), "https://idp.example").is_err());
}

#[test]
fn t53_every_address_of_the_document_is_https_or_loopback_http() {
    for name in ["authorization_endpoint", "token_endpoint", "jwks_uri"] {
        for bad in [
            "http://idp.example/x",
            "ftp://idp.example/x",
            "/relative",
            "javascript:alert(1)",
            "https://u\u{40}idp.example/x",
        ] {
            let d = document("https://idp.example", json!({ name: bad }));
            assert!(
                discovery_of(&d, "https://idp.example").is_err(),
                "{name} {bad}"
            );
        }
        for good in [
            "http://127.0.0.1:9/x",
            "http://localhost/x",
            "https://elsewhere.example/x",
        ] {
            let d = document("https://idp.example", json!({ name: good }));
            assert!(
                discovery_of(&d, "https://idp.example").is_ok(),
                "{name} {good}"
            );
        }
        let mut d = document("https://idp.example", json!({}));
        d.as_object_mut().unwrap().remove(name);
        assert!(
            discovery_of(&d, "https://idp.example").is_err(),
            "no {name}"
        );
    }
}
