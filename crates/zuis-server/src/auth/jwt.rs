//! zuisd's own tokens (@ref SERVER-5): a JWT signed with HS256, header `typ`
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
