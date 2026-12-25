//! The identity provider as zuisd knows it: its discovery document, its keys,
//! and whether it answered the last time (SERVER-5).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::keys::{Key, parse_jwks};
use crate::auth::config::{loopback_host, parts};
use crate::auth::crypto::random_text;
use crate::auth::unix_now;

/// One request to the identity provider is given this long.
const TIMEOUT: Duration = Duration::from_secs(5);
/// A discovery document, a JWKS or a token answer is at most this big.
pub const MAX_BODY: usize = 1024 * 1024;
/// The keys are fetched again for an unknown `kid` at most this often.
const REFETCH: Duration = Duration::from_secs(60);
pub const FILE: &str = "oidc-jwks.json";

pub struct Settings {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub audience: String,
    /// `ZUIS_PUBLIC_URL` and `/v1/auth/oidc/callback`.
    pub redirect_uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovery {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
}

/// What is kept in the JWKS file: public keys and addresses only.
#[derive(Serialize, Deserialize)]
struct Saved {
    issuer: String,
    discovery: Value,
    jwks: Value,
    fetched_at: i64,
}

#[derive(Default)]
struct State {
    discovery: Option<Discovery>,
    keys: Vec<Key>,
    /// The last fetch worked.
    up: bool,
    last_refetch: Option<Instant>,
}

pub struct Idp {
    pub settings: Settings,
    http: reqwest::Client,
    state: Mutex<State>,
    file: Option<PathBuf>,
}

/// Why the identity provider could not be used.
#[derive(Debug)]
pub enum Failure {
    /// It did not answer.
    Down(String),
    /// It answered with something that does not do.
    Bad(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Down(m) | Self::Bad(m) => f.write_str(m),
        }
    }
}

/// An address the identity provider gave must be https, or http on loopback.
fn endpoint_ok(url: &str) -> bool {
    parts(url).is_some_and(|p| p.scheme == "https" || (p.scheme == "http" && loopback_host(p.host)))
}

fn discovery_of(document: &Value, issuer: &str) -> Result<Discovery, String> {
    let get = |name: &str| {
        let value = document
            .get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("the discovery document has no {name}"))?;
        if endpoint_ok(value) {
            Ok(value.to_owned())
        } else {
            Err(format!("the {name} of the discovery document is not https"))
        }
    };
    if document.get("issuer").and_then(Value::as_str) != Some(issuer) {
        return Err("the issuer of the discovery document is not the one asked for".into());
    }
    Ok(Discovery {
        authorization_endpoint: get("authorization_endpoint")?,
        token_endpoint: get("token_endpoint")?,
        jwks_uri: get("jwks_uri")?,
    })
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Idp {
    pub fn new(settings: Settings, file: Option<PathBuf>) -> Self {
        let http = zuis_api::tls::builder()
            .timeout(TIMEOUT)
            .redirect(Policy::none())
            .user_agent("zuisd")
            .build()
            .unwrap_or_default();
        Self {
            settings,
            http,
            state: Mutex::default(),
            file,
        }
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Reads the JWKS file, if it is for this issuer. The keys are then used
    /// for tokens while the issuer does not answer; `up` stays false.
    pub fn load_file(&self) {
        let Some(path) = &self.file else { return };
        let Ok(meta) = fs::symlink_metadata(path) else {
            return;
        };
        if !meta.file_type().is_file() || meta.len() > MAX_BODY as u64 {
            return;
        }
        let Some(saved) = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
        else {
            return;
        };
        if saved.issuer != self.settings.issuer {
            return;
        }
        let keys = parse_jwks(&saved.jwks);
        let discovery = discovery_of(&saved.discovery, &self.settings.issuer).ok();
        let mut state = lock(&self.state);
        state.keys = keys;
        state.discovery = discovery;
    }

    fn save(&self, discovery: &Value, jwks: &Value) -> Result<(), String> {
        let Some(path) = &self.file else {
            return Ok(());
        };
        let saved = Saved {
            issuer: self.settings.issuer.clone(),
            discovery: discovery.clone(),
            jwks: jwks.clone(),
            fetched_at: unix_now(),
        };
        let bytes = serde_json::to_vec(&saved).map_err(|e| e.to_string())?;
        let tmp = path.with_extension(format!(
            "tmp-{}",
            random_text(6).map_err(|e| e.to_string())?
        ));
        let write = || -> std::io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&tmp, path)
        };
        write().map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("{}: {e}", path.display())
        })
    }

    async fn get_json(&self, url: &str) -> Result<Value, Failure> {
        let mut response = self
            .http
            .get(url)
            .header("accept", "application/json")
            .send()
            .await
            .map_err(|e| Failure::Down(format!("{url}: {}", short(&e))))?;
        if !response.status().is_success() {
            return Err(Failure::Bad(format!(
                "{url}: answered {}",
                response.status()
            )));
        }
        let body = read_limited(&mut response, url).await?;
        serde_json::from_slice(&body)
            .map_err(|_| Failure::Bad(format!("{url}: the answer is not JSON")))
    }

    /// Fetches the discovery document and the JWKS, keeps them and writes the
    /// JWKS file. The keys of the last fetch replace the old ones.
    pub async fn refresh(&self) -> Result<(), Failure> {
        let url = format!(
            "{}/.well-known/openid-configuration",
            self.settings.issuer.trim_end_matches('/')
        );
        let document = self.get_json(&url).await?;
        let discovery = discovery_of(&document, &self.settings.issuer).map_err(Failure::Bad)?;
        let jwks = self.get_json(&discovery.jwks_uri).await?;
        let keys = parse_jwks(&jwks);
        if keys.is_empty() {
            return Err(Failure::Bad(format!(
                "{}: no key that zuisd can use (RS256 or ES256)",
                discovery.jwks_uri
            )));
        }
        {
            let mut state = lock(&self.state);
            state.discovery = Some(discovery);
            state.keys = keys;
            state.up = true;
        }
        if let Err(e) = self.save(&document, &jwks) {
            eprintln!("zuisd: warning: cannot write the JWKS file: {e}");
        }
        Ok(())
    }

    /// A fetch that did not work: the issuer is down until one does.
    pub fn down(&self) {
        lock(&self.state).up = false;
    }

    /// Fetches the keys again because a token names one that is not known. At
    /// most once a minute; `true` when new keys were taken.
    pub async fn refetch_keys(&self) -> bool {
        let uri = {
            let mut state = lock(&self.state);
            if state.last_refetch.is_some_and(|at| at.elapsed() < REFETCH) {
                return false;
            }
            let Some(discovery) = &state.discovery else {
                return false;
            };
            let uri = discovery.jwks_uri.clone();
            state.last_refetch = Some(Instant::now());
            uri
        };
        let Ok(jwks) = self.get_json(&uri).await else {
            return false;
        };
        let keys = parse_jwks(&jwks);
        if keys.is_empty() {
            return false;
        }
        lock(&self.state).keys = keys;
        true
    }

    pub fn keys(&self) -> Vec<Key> {
        lock(&self.state).keys.clone()
    }

    pub fn discovery(&self) -> Option<Discovery> {
        lock(&self.state).discovery.clone()
    }

    pub fn is_up(&self) -> bool {
        lock(&self.state).up
    }
}

/// An error of the network, without the address inside it twice.
pub fn short(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "timed out".into()
    } else if error.is_connect() {
        "cannot connect".into()
    } else {
        "the request failed".into()
    }
}

/// The body of an answer, up to `MAX_BODY` bytes.
pub async fn read_limited(response: &mut reqwest::Response, url: &str) -> Result<Vec<u8>, Failure> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| Failure::Down(format!("{url}: {}", short(&e))))?
    {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(Failure::Bad(format!("{url}: the answer is too big")));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// How long `keep_fresh` waits.
#[derive(Debug, Clone, Copy)]
pub struct Pacing {
    /// After a fetch that worked, and the longest wait after one that did not.
    pub ok: Duration,
    /// After the first fetch that did not work; each next wait is twice as long.
    pub first: Duration,
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            ok: Duration::from_secs(300),
            first: Duration::from_secs(30),
        }
    }
}

/// Keeps the keys fresh: every few minutes, and again with a longer wait each
/// time a fetch fails. `answered` says whether the fetch at start worked.
pub async fn keep_fresh(idp: std::sync::Arc<Idp>, answered: bool, pacing: Pacing) {
    let (ok_wait, first_wait) = (pacing.ok, pacing.first);
    let mut wait = first_wait;
    let mut warned = !answered;
    tokio::time::sleep(if answered { ok_wait } else { wait }).await;
    loop {
        match idp.refresh().await {
            Ok(()) => {
                if warned {
                    eprintln!("zuisd: the identity provider answers again");
                    warned = false;
                }
                wait = first_wait;
                tokio::time::sleep(ok_wait).await;
            }
            Err(e) => {
                idp.down();
                if !warned {
                    eprintln!(
                        "zuisd: warning: the identity provider does not answer ({e}); \
                         the local ways work, and zuisd tries again"
                    );
                    warned = true;
                }
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(ok_wait);
            }
        }
    }
}

#[cfg(test)]
mod tests {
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
}
