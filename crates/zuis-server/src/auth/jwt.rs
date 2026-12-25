//! zuisd's own tokens (SERVER-5): a JWT signed with HS256, header `typ`
//! `at+jwt`. Only that one algorithm is read, whatever the header says.

use serde::{Deserialize, Serialize};

use super::crypto::{base64url, hmac_sha256, same, unbase64};

pub const ISSUER: &str = "zuisd";
pub const AUDIENCE: &str = "zuis";
/// How long a token lives, in seconds.
pub const LIFETIME: i64 = 900;
const TYPE: &str = "at+jwt";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    pub iss: String,
    pub aud: String,
    /// The client's name.
    pub sub: String,
    /// The client's generation when the token was made.
    #[serde(rename = "gen")]
    pub generation: i64,
    pub iat: i64,
    pub exp: i64,
    pub jti: String,
}

impl Claims {
    pub fn new(client: &str, generation: i64, now: i64, jti: String) -> Self {
        Self {
            iss: ISSUER.into(),
            aud: AUDIENCE.into(),
            sub: client.into(),
            generation,
            iat: now,
            exp: now + LIFETIME,
            jti,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Header {
    alg: String,
    typ: String,
}

fn part<T: Serialize>(value: &T) -> String {
    base64url(serde_json::to_string(value).unwrap_or_default().as_bytes())
}

pub fn sign(key: &[u8], claims: &Claims) -> String {
    let header = Header {
        alg: "HS256".into(),
        typ: TYPE.into(),
    };
    let signing = format!("{}.{}", part(&header), part(claims));
    let signature = hmac_sha256(key, signing.as_bytes());
    format!("{signing}.{}", base64url(&signature))
}

/// The claims of a token that is ours and has not ended. Whether its client
/// still stands is for the caller to ask.
pub fn verify(key: &[u8], token: &str, now: i64) -> Option<Claims> {
    let mut parts = token.split('.');
    let (header, claims, signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let expected = hmac_sha256(key, format!("{header}.{claims}").as_bytes());
    if !same(&expected, &unbase64(signature)?) {
        return None;
    }
    let header: Header = serde_json::from_slice(&unbase64(header)?).ok()?;
    if header.alg != "HS256" || header.typ != TYPE {
        return None;
    }
    let claims: Claims = serde_json::from_slice(&unbase64(claims)?).ok()?;
    (claims.iss == ISSUER && claims.aud == AUDIENCE && claims.exp > now).then_some(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
