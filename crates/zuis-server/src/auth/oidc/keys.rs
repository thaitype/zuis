//! The keys of an identity provider and the checks of a JWT signed with them
//! (@ref SERVER-7). Only RS256 and ES256 are read, whatever else a header says.

use ring::signature::{
    self, ECDSA_P256_SHA256_FIXED, RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents,
};
use serde_json::Value;

use crate::auth::crypto::unbase64;

/// The two algorithms that are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alg {
    Rs256,
    Es256,
}

impl Alg {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "RS256" => Some(Self::Rs256),
            "ES256" => Some(Self::Es256),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Material {
    Rsa {
        n: Vec<u8>,
        e: Vec<u8>,
    },
    /// An uncompressed P-256 point: `04 || x || y`.
    Ec {
        point: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub kid: Option<String>,
    pub material: Material,
}

impl Key {
    fn fits(&self, alg: Alg) -> bool {
        matches!(
            (&self.material, alg),
            (Material::Rsa { .. }, Alg::Rs256) | (Material::Ec { .. }, Alg::Es256)
        )
    }

    fn verifies(&self, input: &[u8], signature: &[u8]) -> bool {
        match &self.material {
            Material::Rsa { n, e } => RsaPublicKeyComponents { n, e }
                .verify(&RSA_PKCS1_2048_8192_SHA256, input, signature)
                .is_ok(),
            Material::Ec { point } => {
                signature::UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point)
                    .verify(input, signature)
                    .is_ok()
            }
        }
    }
}

fn text<'a>(jwk: &'a Value, name: &str) -> Option<&'a str> {
    jwk.get(name).and_then(Value::as_str)
}

fn one(jwk: &Value) -> Option<Key> {
    // A key for encryption, or for another algorithm, is not one to check with.
    if text(jwk, "use").is_some_and(|u| u != "sig") {
        return None;
    }
    let material = match text(jwk, "kty")? {
        "RSA" => {
            if text(jwk, "alg").is_some_and(|a| a != "RS256") {
                return None;
            }
            let n = unbase64(text(jwk, "n")?)?;
            let e = unbase64(text(jwk, "e")?)?;
            // ring wants no leading zero, and 2048 bits at least.
            if n.len() < 256 || n.first() == Some(&0) || e.is_empty() {
                return None;
            }
            Material::Rsa { n, e }
        }
        "EC" => {
            if text(jwk, "alg").is_some_and(|a| a != "ES256") || text(jwk, "crv")? != "P-256" {
                return None;
            }
            let x = unbase64(text(jwk, "x")?)?;
            let y = unbase64(text(jwk, "y")?)?;
            if x.len() != 32 || y.len() != 32 {
                return None;
            }
            Material::Ec {
                point: [&[4u8][..], &x, &y].concat(),
            }
        }
        _ => return None,
    };
    Some(Key {
        kid: text(jwk, "kid").map(str::to_owned),
        material,
    })
}

/// The keys of a JWKS that can be used to check a signature; the rest is left out.
pub fn parse_jwks(jwks: &Value) -> Vec<Key> {
    jwks.get("keys")
        .and_then(Value::as_array)
        .map(|keys| keys.iter().filter_map(one).collect())
        .unwrap_or_default()
}

/// A JWT cut into its parts, not yet trusted.
pub struct Token<'a> {
    pub header: Value,
    pub claims: Value,
    signing: &'a str,
    signature: Vec<u8>,
}

/// The parts of a compact JWT, or `None` if it is not one.
pub fn split(token: &str) -> Option<Token<'_>> {
    let mut parts = token.split('.');
    let (header, claims, signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let object = |part: &str| {
        serde_json::from_slice::<Value>(&unbase64(part)?)
            .ok()
            .filter(Value::is_object)
    };
    Some(Token {
        header: object(header)?,
        claims: object(claims)?,
        signing: &token[..header.len() + 1 + claims.len()],
        signature: unbase64(signature)?,
    })
}

/// The `iss` of a token that has not been checked. It only says which checker
/// to hand the token to; nothing is trusted because of it.
pub fn claimed_issuer(token: &str) -> Option<String> {
    split(token)?.claims.get("iss")?.as_str().map(str::to_owned)
}

/// Why a signature did not check.
#[derive(Debug, PartialEq, Eq)]
pub enum Unsigned {
    /// No key of this `kid`: the keys may have been rotated.
    UnknownKey,
    /// Anything else.
    Bad,
}

impl Token<'_> {
    pub fn alg(&self) -> Option<Alg> {
        Alg::parse(self.header.get("alg")?.as_str()?)
    }

    /// Checks the signature with the key of the header's `kid`, or with each
    /// key of the right kind when the header has none.
    pub fn check(&self, keys: &[Key]) -> Result<(), Unsigned> {
        let alg = self.alg().ok_or(Unsigned::Bad)?;
        let kid = match self.header.get("kid") {
            None => None,
            Some(Value::String(kid)) => Some(kid.as_str()),
            Some(_) => return Err(Unsigned::Bad),
        };
        let mut candidates = keys
            .iter()
            .filter(|k| k.fits(alg) && kid.is_none_or(|kid| k.kid.as_deref() == Some(kid)))
            .peekable();
        if candidates.peek().is_none() {
            return Err(Unsigned::UnknownKey);
        }
        if candidates.any(|k| k.verifies(self.signing.as_bytes(), &self.signature)) {
            Ok(())
        } else {
            Err(Unsigned::Bad)
        }
    }

    /// The `typ` of an access token, if the IdP sets one, is `at+jwt` (RFC 9068)
    /// or `JWT`, which Hydra and Keycloak set on theirs; any other is not an
    /// access token. What keeps an ID token from passing is the audience.
    pub fn typ_ok(&self) -> bool {
        match self.header.get("typ") {
            None => true,
            Some(Value::String(t)) => ["at+jwt", "application/at+jwt", "jwt"]
                .iter()
                .any(|ok| t.eq_ignore_ascii_case(ok)),
            Some(_) => false,
        }
    }
}

fn aud_has(claims: &Value, wanted: &str) -> bool {
    match claims.get("aud") {
        Some(Value::String(a)) => a == wanted,
        Some(Value::Array(all)) => all.iter().any(|a| a.as_str() == Some(wanted)),
        _ => false,
    }
}

fn number(claims: &Value, name: &str) -> Option<i64> {
    let v = claims.get(name)?;
    v.as_i64()
        .or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
}

/// What an access token must say.
pub struct Access<'a> {
    pub issuer: &'a str,
    pub audience: &'a str,
    pub now: i64,
}

/// The `sub` of an access token whose claims are right: `iss` exact, `aud`
/// holding ours, `exp` not passed, `nbf` not ahead by more than a minute.
pub fn access_subject(claims: &Value, want: &Access<'_>) -> Option<String> {
    // A `nonce` belongs to an ID token.
    if claims.get("nonce").is_some() {
        return None;
    }
    if claims.get("iss").and_then(Value::as_str) != Some(want.issuer)
        || !aud_has(claims, want.audience)
        || number(claims, "exp")? <= want.now
        || number(claims, "nbf").is_some_and(|nbf| nbf > want.now + LEEWAY)
    {
        return None;
    }
    subject(claims)
}

fn subject(claims: &Value) -> Option<String> {
    let sub = claims.get("sub")?.as_str()?;
    (!sub.is_empty() && sub.len() <= 256).then(|| sub.to_owned())
}

/// What an ID token must say.
pub struct Identity<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    pub nonce: &'a str,
    pub now: i64,
}

/// Seconds of difference between clocks that are let pass.
pub const LEEWAY: i64 = 60;

/// The `sub` of an ID token whose claims are right (@ref SERVER-7).
pub fn id_subject(claims: &Value, want: &Identity<'_>) -> Option<String> {
    if claims.get("iss").and_then(Value::as_str) != Some(want.issuer)
        || !aud_has(claims, want.client_id)
        || claims.get("nonce").and_then(Value::as_str) != Some(want.nonce)
        || number(claims, "exp")? + LEEWAY <= want.now
        || number(claims, "iat")? > want.now + LEEWAY
    {
        return None;
    }
    if let Some(azp) = claims.get("azp")
        && azp.as_str() != Some(want.client_id)
    {
        return None;
    }
    subject(claims)
}

#[cfg(test)]
#[path = "../../../tests/unit/oidc_keys.rs"]
mod tests;
