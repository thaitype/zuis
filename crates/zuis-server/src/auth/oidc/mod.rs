//! OIDC (@ref SERVER-7): the login of a browser through an identity provider, and
//! the bearer tokens that the provider issues to machines.

pub mod idp;
pub mod keys;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use zuis_core::{CoreError, ErrorCode};

use super::browser::NewSession;
use super::crypto::{base64url, hex, random_text, same};
use super::{Auth, internal, lock, unix_now};
use idp::{Failure, Idp, read_limited, short};
use keys::{Access, Identity, Unsigned};

/// `via` of a browser that signed in through the identity provider.
pub const VIA_OIDC: &str = "web-oidc";
/// `via` of a machine that came in with a token of the identity provider.
pub const VIA_CLIENT_OIDC: &str = "client-oidc";
/// A login that is not finished is kept this long, and at most this many.
const LOGIN_LIFE: Duration = Duration::from_secs(10 * 60);
const MAX_LOGINS: usize = 64;
/// The longest return path that is kept.
const MAX_RETURN: usize = 512;

struct Pending {
    verifier: String,
    nonce: String,
    return_to: String,
    at: Instant,
}

/// OIDC as it is turned on: the provider and the logins under way.
pub struct Oidc {
    pub idp: Arc<Idp>,
    /// By the sha256 of `state`.
    pending: Mutex<HashMap<String, Pending>>,
}

impl Oidc {
    pub fn new(idp: Arc<Idp>) -> Self {
        Self {
            idp,
            pending: Mutex::default(),
        }
    }
}

/// A login that began: where to send the browser, and the value of the
/// `__Host-zuis_oidc` cookie that ties the login to it.
pub struct Started {
    pub location: String,
    pub cookie: String,
}

/// A login that ended: the session, and where to send the browser.
pub struct Finished {
    pub session: NewSession,
    pub subject: String,
    pub return_to: String,
}

fn sha(text: &str) -> String {
    use sha2::{Digest, Sha256};
    hex(&Sha256::digest(text.as_bytes()))
}

/// A path of this site, and nothing that a browser could take for another
/// site: it starts with one `/`, and has no `\`, control characters or
/// non-ASCII characters.
pub fn local_path(path: Option<&str>) -> String {
    let ok = |p: &str| {
        p.starts_with('/')
            && !p.starts_with("//")
            && p.len() <= MAX_RETURN
            && p.bytes().all(|b| b.is_ascii_graphic() && b != b'\\')
    };
    match path {
        Some(p) if ok(p) => p.to_owned(),
        _ => "/".to_owned(),
    }
}

/// `application/x-www-form-urlencoded` of one value.
pub fn form_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn failed(why: &str) -> CoreError {
    CoreError::new(ErrorCode::OidcFailed, why.to_owned())
}

fn unavailable() -> CoreError {
    CoreError::new(
        ErrorCode::IdpUnavailable,
        "the identity provider does not answer",
    )
}

fn from_idp(error: Failure) -> CoreError {
    match error {
        Failure::Down(_) => unavailable(),
        Failure::Bad(_) => failed("the identity provider sent something that does not check"),
    }
}

impl Auth {
    pub fn oidc(&self) -> Option<&Arc<Oidc>> {
        self.oidc.as_ref()
    }

    /// The IdP's token URL and zuis's audience, for `GET /v1/auth/status`,
    /// once the discovery document is known.
    pub fn oidc_status(&self) -> Option<(String, String)> {
        let oidc = self.oidc.as_ref()?;
        let discovery = oidc.idp.discovery()?;
        Some((discovery.token_endpoint, oidc.idp.settings.audience.clone()))
    }

    /// Begins a login (@ref SERVER-7): the address of the provider to send the
    /// browser to.
    pub fn oidc_start(&self, return_to: Option<&str>) -> Result<Started, CoreError> {
        let oidc = self
            .oidc
            .as_ref()
            .ok_or_else(|| CoreError::new(ErrorCode::InvalidRequest, "OIDC is off"))?;
        let discovery = oidc
            .idp
            .discovery()
            .filter(|_| oidc.idp.is_up())
            .ok_or_else(unavailable)?;
        let random = || random_text(32).map_err(|e| internal("no random bytes", e));
        let (state, nonce, verifier) = (random()?, random()?, random()?);
        let challenge = {
            use sha2::{Digest, Sha256};
            base64url(&Sha256::digest(verifier.as_bytes()))
        };
        let key = sha(&state);
        {
            let mut pending = lock(&oidc.pending);
            pending.retain(|_, p| p.at.elapsed() < LOGIN_LIFE);
            while pending.len() >= MAX_LOGINS {
                let Some(oldest) = pending
                    .iter()
                    .min_by_key(|(_, p)| p.at)
                    .map(|(k, _)| k.clone())
                else {
                    break;
                };
                pending.remove(&oldest);
            }
            pending.insert(
                key.clone(),
                Pending {
                    verifier,
                    nonce: nonce.clone(),
                    return_to: local_path(return_to),
                    at: Instant::now(),
                },
            );
        }
        let s = &oidc.idp.settings;
        let query = [
            ("response_type", "code"),
            ("client_id", &s.client_id),
            ("redirect_uri", &s.redirect_uri),
            ("scope", "openid"),
            ("state", &state),
            ("nonce", &nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("audience", &s.audience),
        ]
        .iter()
        .map(|(k, v)| format!("{k}={}", form_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
        let sep = if discovery.authorization_endpoint.contains('?') {
            '&'
        } else {
            '?'
        };
        Ok(Started {
            location: format!("{}{sep}{query}", discovery.authorization_endpoint),
            cookie: key,
        })
    }

    /// Ends a login: `state` must be the one of a login that began here, in
    /// the browser that holds `cookie`, and is used once.
    pub async fn oidc_callback(
        &self,
        code: &str,
        state: &str,
        cookie: Option<&str>,
    ) -> Result<Finished, CoreError> {
        let oidc = self
            .oidc
            .as_ref()
            .ok_or_else(|| CoreError::new(ErrorCode::InvalidRequest, "OIDC is off"))?;
        let key = sha(state);
        let pending = lock(&oidc.pending).remove(&key);
        let bound = cookie.is_some_and(|c| same(c.as_bytes(), key.as_bytes()));
        let Some(pending) = pending.filter(|p| bound && p.at.elapsed() < LOGIN_LIFE) else {
            return Err(failed("this login did not begin here, or it is over"));
        };
        let idp = &oidc.idp;
        let discovery = idp.discovery().ok_or_else(unavailable)?;
        let s = &idp.settings;
        let body = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", s.redirect_uri.as_str()),
            ("code_verifier", pending.verifier.as_str()),
        ]
        .iter()
        .map(|(k, v)| format!("{k}={}", form_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
        let mut response = idp
            .http()
            .post(&discovery.token_endpoint)
            .basic_auth(
                form_encode(&s.client_id),
                Some(form_encode(&s.client_secret)),
            )
            .header("content-type", "application/x-www-form-urlencoded")
            .header("accept", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| {
                let down = e.is_connect() || e.is_timeout();
                if down {
                    idp.down();
                    unavailable()
                } else {
                    failed(&format!("the token request failed: {}", short(&e)))
                }
            })?;
        if !response.status().is_success() {
            return Err(failed("the identity provider refused the code"));
        }
        let bytes = read_limited(&mut response, &discovery.token_endpoint)
            .await
            .map_err(from_idp)?;
        let answer: Value =
            serde_json::from_slice(&bytes).map_err(|_| failed("the token answer is not JSON"))?;
        let field = |name: &str| answer.get(name).and_then(Value::as_str);
        let (Some(id_token), Some(access_token)) = (field("id_token"), field("access_token"))
        else {
            return Err(failed(
                "the token answer has no ID token or no access token",
            ));
        };
        let now = unix_now();
        let id_claims = self
            .checked(oidc, id_token, false)
            .await
            .ok_or_else(|| failed("the ID token does not check"))?;
        let subject = keys::id_subject(
            &id_claims,
            &Identity {
                issuer: &s.issuer,
                client_id: &s.client_id,
                nonce: &pending.nonce,
                now,
            },
        )
        .ok_or_else(|| failed("the ID token does not say what it must"))?;
        // The access token must be one that zuis accepts, for the same person.
        let access = self
            .checked(oidc, access_token, true)
            .await
            .ok_or_else(|| failed("the access token does not check"))?;
        let access_subject = keys::access_subject(
            &access,
            &Access {
                issuer: &s.issuer,
                audience: &s.audience,
                now,
            },
        )
        .ok_or_else(|| failed("the access token is not for zuis"))?;
        if access_subject != subject {
            return Err(failed("the access token is for somebody else"));
        }
        let session = self.new_session_for(VIA_OIDC, Some(&subject)).await?;
        Ok(Finished {
            session,
            subject,
            return_to: pending.return_to,
        })
    }

    /// The claims of a JWT of the provider whose signature checks, with the
    /// keys fetched again once when its `kid` is not known.
    async fn checked(&self, oidc: &Oidc, token: &str, access: bool) -> Option<Value> {
        let parsed = keys::split(token)?;
        if access && !parsed.typ_ok() {
            return None;
        }
        match parsed.check(&oidc.idp.keys()) {
            Ok(()) => {}
            Err(Unsigned::UnknownKey) => {
                if !oidc.idp.refetch_keys().await {
                    return None;
                }
                parsed.check(&oidc.idp.keys()).ok()?;
            }
            Err(Unsigned::Bad) => return None,
        }
        Some(parsed.claims)
    }

    /// The actor of a bearer token of the provider, if it is one that zuis
    /// accepts: signature, `iss`, `aud`, `exp` and `typ`.
    pub async fn oidc_bearer(&self, token: &str) -> Option<String> {
        let oidc = self.oidc.as_ref()?;
        let claims = self.checked(oidc, token, true).await?;
        let s = &oidc.idp.settings;
        keys::access_subject(
            &claims,
            &Access {
                issuer: &s.issuer,
                audience: &s.audience,
                now: unix_now(),
            },
        )
    }
}
