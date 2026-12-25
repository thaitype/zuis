//! The keys of an identity provider and the checks of a JWT signed with them
//! (SERVER-5). Only RS256 and ES256 are read, whatever else a header says.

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

/// The `sub` of an ID token whose claims are right (SERVER-5).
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
mod tests {
    use super::*;
    use crate::auth::crypto::base64url;
    use ring::rand::SystemRandom;
    use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
    use serde_json::json;

    /// An RS256 token and the public half of its key, made once with OpenSSL.
    /// The private key is not kept.
    const RS_N: &str = "qoFZ8vkQ9q64UK4_-etsuFajE2fBppxB0vUAq4pMpkCcqiqq0dmxAqX8x43ClPE85vceqx6WuqLu2hmaxvCv8F28VIRs4GKKHIDCLc2y8IyCd5L_3jM3G1NVGYJ1Ik_hdM4ik4p4P6b8BmgPTPbLYmaGaCDQ2KdRD82AB6rtbCrc1T3sDdi4oBYk1qdVRIkIThOZd8Vcl-na4rqKK1XVVLcX3lrJQuPcxd0H_UExk6rqk4DyapJNaiTQ8wu73zihp4SYTHR2wNEBRzusEenaC29mMWxkDH2mULX7iYLPX7LN2YGXwmA9T2cYEMYvbz5NrjA8X6Frmt-jJUlZdZfiKQ";
    const RS_TOKEN: &str = "eyJhbGciOiAiUlMyNTYiLCAidHlwIjogImF0K2p3dCIsICJraWQiOiAicnMxIn0.eyJpc3MiOiAiaHR0cHM6Ly9pZHAudGVzdCIsICJzdWIiOiAiZml4dHVyZSIsICJhdWQiOiAienVpcyIsICJleHAiOiA0MDAwMDAwMDAwfQ.ko0qNW3uQtUhRqFunIEBAXZVXNtJIUjS1i5g8PKsZpF7QqoZzeMFkU1MX0_7rDfuVn8pHMxDfIrHp-zFh6LwsWZvWYrWfapwGh5r-1KBmJb58s-YWo49b3CpPUF37kfj0wvKF1drJHpa4dEsCtn6he9dEIMrzclUVq0A5MNgTgfsu7fsRir2pZBwtFo5jjAAB78lyAR-4jJJu02YE3TeWxmChVYKPNpWj0AeOXnxnRk-hUJWW-hLoD1dSY84VmR39kZDkAWEm0Xb_2ijyxZ6NSzNFaMXZKY0dFdS35bPuFn8LkLFvSDh3uqEHNyj290UmC2G84fasFlgeZo1yKT3Ew";

    fn rsa_key() -> Key {
        one(&json!({"kty": "RSA", "kid": "rs1", "use": "sig", "alg": "RS256", "n": RS_N, "e": "AQAB"}))
            .expect("key")
    }

    struct Ec {
        pair: EcdsaKeyPair,
        key: Key,
    }

    fn ec(kid: &str) -> Ec {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .unwrap();
        let point = pair.public_key().as_ref().to_vec();
        let jwk = json!({"kty": "EC", "crv": "P-256", "kid": kid,
            "x": base64url(&point[1..33]), "y": base64url(&point[33..])});
        Ec {
            key: one(&jwk).unwrap(),
            pair,
        }
    }

    fn sign(pair: &EcdsaKeyPair, header: Value, claims: Value) -> String {
        let input = format!(
            "{}.{}",
            base64url(header.to_string().as_bytes()),
            base64url(claims.to_string().as_bytes())
        );
        let signature = pair.sign(&SystemRandom::new(), input.as_bytes()).unwrap();
        format!("{input}.{}", base64url(signature.as_ref()))
    }

    #[test]
    fn t50_an_rs256_token_checks_with_its_key_and_not_with_a_changed_token() {
        let token = split(RS_TOKEN).unwrap();
        assert_eq!(token.alg(), Some(Alg::Rs256));
        assert_eq!(token.check(&[rsa_key()]), Ok(()));
        assert!(token.typ_ok());
        // One letter of the claims changed: the signature no longer fits.
        let mut parts: Vec<String> = RS_TOKEN.split('.').map(str::to_owned).collect();
        parts[1] =
            base64url(br#"{"iss":"https://idp.test","sub":"other","aud":"zuis","exp":4000000000}"#);
        let forged = parts.join(".");
        assert_eq!(
            split(&forged).unwrap().check(&[rsa_key()]),
            Err(Unsigned::Bad)
        );
    }

    #[test]
    fn t50_an_es256_token_checks_with_its_key_only() {
        let (one_key, other) = (ec("a"), ec("a"));
        let token = sign(
            &one_key.pair,
            json!({"alg": "ES256", "kid": "a"}),
            json!({"sub": "x"}),
        );
        let parsed = split(&token).unwrap();
        assert_eq!(parsed.check(std::slice::from_ref(&one_key.key)), Ok(()));
        // The same kid, another key.
        assert_eq!(parsed.check(&[other.key]), Err(Unsigned::Bad));
    }

    #[test]
    fn t50_the_kid_picks_the_key_and_an_unknown_one_is_said() {
        let (a, b) = (ec("a"), ec("b"));
        let keys = [a.key.clone(), b.key.clone()];
        let by_b = sign(&b.pair, json!({"alg": "ES256", "kid": "b"}), json!({}));
        assert_eq!(split(&by_b).unwrap().check(&keys), Ok(()));
        let by_c = sign(&b.pair, json!({"alg": "ES256", "kid": "c"}), json!({}));
        assert_eq!(
            split(&by_c).unwrap().check(&keys),
            Err(Unsigned::UnknownKey)
        );
        // A kid of one key with the signature of the other.
        let crossed = sign(&b.pair, json!({"alg": "ES256", "kid": "a"}), json!({}));
        assert_eq!(split(&crossed).unwrap().check(&keys), Err(Unsigned::Bad));
        // No kid: every key of the kind is tried.
        let none = sign(&b.pair, json!({"alg": "ES256"}), json!({}));
        assert_eq!(split(&none).unwrap().check(&keys), Ok(()));
        // A kid that is not text.
        let odd = sign(&b.pair, json!({"alg": "ES256", "kid": 1}), json!({}));
        assert_eq!(split(&odd).unwrap().check(&keys), Err(Unsigned::Bad));
    }

    #[test]
    fn t50_no_other_algorithm_is_read() {
        let e = ec("a");
        for alg in [
            "none", "HS256", "HS512", "PS256", "ES384", "EdDSA", "rs256", "",
        ] {
            let token = sign(&e.pair, json!({"alg": alg, "kid": "a"}), json!({}));
            assert_eq!(
                split(&token).unwrap().check(std::slice::from_ref(&e.key)),
                Err(Unsigned::Bad),
                "{alg}"
            );
        }
        // The algorithm and the key must be of one kind: an EC key does not
        // check a token that says RS256, nor an RSA key one that says ES256.
        let as_rs = sign(&e.pair, json!({"alg": "RS256", "kid": "a"}), json!({}));
        assert_eq!(
            split(&as_rs).unwrap().check(std::slice::from_ref(&e.key)),
            Err(Unsigned::UnknownKey)
        );
        let rs = split(RS_TOKEN).unwrap();
        assert_eq!(rs.check(&[e.key]), Err(Unsigned::UnknownKey));
        // A missing or empty signature.
        assert!(split("eyJhbGciOiJub25lIn0.e30.").is_some());
        assert_eq!(
            split("eyJhbGciOiJub25lIn0.e30.")
                .unwrap()
                .check(&[rsa_key()]),
            Err(Unsigned::Bad)
        );
    }

    #[test]
    fn t50_a_token_that_is_not_three_json_parts_is_not_split() {
        for bad in [
            "",
            "a.b",
            "a.b.c.d",
            "!!.!!.!!",
            "e30.e30",
            "W10.e30.AA",
            "e30.W10.AA",
        ] {
            assert!(split(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn t50_the_issuer_is_read_to_choose_a_checker_and_trusted_for_nothing() {
        let t = format!(
            "{}.{}.AA",
            base64url(b"{}"),
            base64url(br#"{"iss":"https://a"}"#)
        );
        assert_eq!(claimed_issuer(&t).as_deref(), Some("https://a"));
        assert_eq!(claimed_issuer("not a token"), None);
        let none = format!("{}.{}.AA", base64url(b"{}"), base64url(b"{}"));
        assert_eq!(claimed_issuer(&none), None);
    }

    #[test]
    fn t50_only_signing_keys_of_a_usable_kind_are_kept() {
        let e = ec("e");
        let jwks = json!({"keys": [
            {"kty": "RSA", "kid": "enc", "use": "enc", "n": RS_N, "e": "AQAB"},
            {"kty": "RSA", "kid": "ps", "alg": "PS256", "n": RS_N, "e": "AQAB"},
            {"kty": "RSA", "kid": "small", "n": "AQAB", "e": "AQAB"},
            {"kty": "EC", "kid": "p384", "crv": "P-384", "x": "AA", "y": "AA"},
            {"kty": "oct", "kid": "hs", "k": "AAAA"},
            {"kty": "RSA", "kid": "ok", "n": RS_N, "e": "AQAB"},
            {"kty": "EC", "kid": "e", "crv": "P-256",
             "x": base64url(&match &e.key.material { Material::Ec { point } => point[1..33].to_vec(), _ => vec![] }),
             "y": base64url(&match &e.key.material { Material::Ec { point } => point[33..].to_vec(), _ => vec![] })},
        ]});
        let kids: Vec<_> = parse_jwks(&jwks)
            .into_iter()
            .filter_map(|k| k.kid)
            .collect();
        assert_eq!(kids, ["ok", "e"]);
        assert!(parse_jwks(&json!({})).is_empty());
        assert!(parse_jwks(&json!({"keys": 1})).is_empty());
    }

    fn access(claims: Value, now: i64) -> Option<String> {
        access_subject(
            &claims,
            &Access {
                issuer: "https://idp",
                audience: "zuis",
                now,
            },
        )
    }

    #[test]
    fn t50_an_access_token_needs_iss_aud_exp_and_a_subject() {
        let good = json!({"iss": "https://idp", "aud": "zuis", "exp": 1000, "sub": "ci"});
        assert_eq!(access(good.clone(), 999).as_deref(), Some("ci"));
        assert_eq!(
            access(good.clone(), 1000),
            None,
            "exp is the first second it is over"
        );
        for (name, value) in [
            ("iss", json!("https://idp/")),
            ("iss", json!("https://other")),
            ("aud", json!("other")),
            ("aud", json!(["a", "b"])),
            ("sub", json!("")),
            ("sub", json!(5)),
            ("exp", json!("1000")),
        ] {
            let mut bad = good.clone();
            bad[name] = value.clone();
            assert_eq!(access(bad, 500), None, "{name} {value}");
        }
        let mut many = good.clone();
        many["aud"] = json!(["other", "zuis"]);
        assert!(access(many, 500).is_some());
        for name in ["iss", "aud", "exp", "sub"] {
            let mut gone = good.clone();
            gone.as_object_mut().unwrap().remove(name);
            assert_eq!(access(gone, 500), None, "no {name}");
        }
        let mut id_token = good.clone();
        id_token["nonce"] = json!("n");
        assert_eq!(access(id_token, 500), None, "a nonce is an ID token's");
        let mut early = good.clone();
        early["nbf"] = json!(561);
        assert_eq!(access(early.clone(), 500), None);
        early["nbf"] = json!(560);
        assert!(access(early, 500).is_some());
    }

    fn identity(claims: Value, now: i64) -> Option<String> {
        id_subject(
            &claims,
            &Identity {
                issuer: "https://idp",
                client_id: "web",
                nonce: "n1",
                now,
            },
        )
    }

    #[test]
    fn t50_an_id_token_needs_iss_aud_nonce_exp_iat_and_azp_if_present() {
        let good = json!({"iss": "https://idp", "aud": "web", "nonce": "n1", "exp": 1000,
            "iat": 900, "sub": "ann"});
        assert_eq!(identity(good.clone(), 950).as_deref(), Some("ann"));
        // 60 seconds of leeway at both ends, not 61.
        assert!(identity(good.clone(), 1059).is_some());
        assert!(identity(good.clone(), 1060).is_none());
        assert!(identity(good.clone(), 840).is_some());
        assert!(identity(good.clone(), 839).is_none());
        for (name, value) in [
            ("iss", json!("https://other")),
            ("aud", json!("other")),
            ("nonce", json!("n2")),
            ("azp", json!("other")),
        ] {
            let mut bad = good.clone();
            bad[name] = value.clone();
            assert_eq!(identity(bad, 950), None, "{name}");
        }
        let mut azp = good.clone();
        azp["azp"] = json!("web");
        azp["aud"] = json!(["web", "zuis"]);
        assert!(identity(azp, 950).is_some());
        for name in ["iss", "aud", "nonce", "exp", "iat", "sub"] {
            let mut gone = good.clone();
            gone.as_object_mut().unwrap().remove(name);
            assert_eq!(identity(gone, 950), None, "no {name}");
        }
    }

    #[test]
    fn t50_the_type_of_an_access_token_is_at_jwt_when_it_is_set() {
        let e = ec("a");
        for (typ, ok) in [
            (json!("at+jwt"), true),
            (json!("AT+JWT"), true),
            (json!("application/at+jwt"), true),
            (json!("JWT"), true),
            (json!("jwt"), true),
            (json!("id_token+jwt"), false),
            (json!("logout+jwt"), false),
            (json!(""), false),
            (json!(1), false),
        ] {
            let token = sign(&e.pair, json!({"alg": "ES256", "typ": typ}), json!({}));
            assert_eq!(split(&token).unwrap().typ_ok(), ok, "{typ}");
        }
        let none = sign(&e.pair, json!({"alg": "ES256"}), json!({}));
        assert!(split(&none).unwrap().typ_ok());
    }
}
