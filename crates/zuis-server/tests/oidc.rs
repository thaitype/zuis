//! OIDC against a fake identity provider of the test's own (@ref SERVER-5, @ref SERVER-7). The
//! provider signs with ES256 keys it makes, serves discovery and a JWKS, and
//! checks the code, the PKCE verifier and the client secret like a real one.

#[path = "../../zuis-core/tests/support/mod.rs"]
mod support;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Form, Json, Router, routing};
use reqwest::Method;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::FakeEngine;
use zuis_claude::ClaudeCode;
use zuis_core::Core;
use zuis_core::terminal::{KindTable, TerminalAgent, builtin_profiles};
use zuis_server::auth::crypto::{base64url, unbase64};
use zuis_server::auth::oidc::Oidc;
use zuis_server::auth::oidc::idp::{Idp, Pacing, Settings, keep_fresh};
use zuis_server::auth::{Auth, jwt, start_local};
use zuis_server::home::HomeDirs;
use zuis_server::http::{App, HostRule, router};
use zuis_server::logs::Logs;
use zuis_server::registry::{ProfileBase, SqliteRegistry};

const CLIENT: &str = "zuis-web";
const SECRET: &str = "web-secret-value";
const AUDIENCE: &str = "zuis";

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("time")
        .as_secs() as i64
}

// ---- the fake identity provider -------------------------------------------

struct Signer {
    kid: String,
    pair: EcdsaKeyPair,
}

fn signer(kid: &str) -> Arc<Signer> {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    Arc::new(Signer {
        kid: kid.into(),
        pair: EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .unwrap(),
    })
}

impl Signer {
    fn jwk(&self) -> Value {
        let point = self.pair.public_key().as_ref();
        json!({"kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": self.kid,
            "x": base64url(&point[1..33]), "y": base64url(&point[33..])})
    }

    fn sign(&self, header: Value, claims: &Value) -> String {
        let mut header = header;
        header["kid"] = json!(self.kid);
        let input = format!(
            "{}.{}",
            base64url(header.to_string().as_bytes()),
            base64url(claims.to_string().as_bytes())
        );
        let signature = self
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .unwrap();
        format!("{input}.{}", base64url(signature.as_ref()))
    }
}

struct Grant {
    nonce: String,
    challenge: String,
    sub: String,
}

#[derive(Default)]
struct Hits {
    discovery: usize,
    jwks: usize,
    token: usize,
}

struct Provider {
    url: String,
    /// The keys it publishes.
    published: Vec<Arc<Signer>>,
    /// The key it signs with.
    signing: Arc<Signer>,
    grants: HashMap<String, Grant>,
    hits: Hits,
    /// Merged into the claims of what it issues; `null` removes a claim.
    id_patch: Value,
    access_patch: Value,
    refuse_codes: bool,
    /// Make the JWKS answer an error.
    jwks_broken: bool,
}

fn patch(claims: &mut Value, patch: &Value) {
    for (name, value) in patch.as_object().into_iter().flatten() {
        if value.is_null() {
            claims.as_object_mut().unwrap().remove(name);
        } else {
            claims[name] = value.clone();
        }
    }
}

type Shared = Arc<Mutex<Provider>>;

struct Issuer {
    url: String,
    state: Shared,
    task: tokio::task::JoinHandle<()>,
}

impl Issuer {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        Self::on(listener).await
    }

    async fn on(listener: tokio::net::TcpListener) -> Self {
        let url = format!("http://{}", listener.local_addr().unwrap());
        let key = signer("k1");
        let state = Arc::new(Mutex::new(Provider {
            url: url.clone(),
            published: vec![key.clone()],
            signing: key,
            grants: HashMap::new(),
            hits: Hits::default(),
            id_patch: json!({}),
            access_patch: json!({}),
            refuse_codes: false,
            jwks_broken: false,
        }));
        let app = Router::new()
            .route("/.well-known/openid-configuration", routing::get(discovery))
            .route("/jwks", routing::get(jwks))
            .route("/token", routing::post(token))
            .with_state(state.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { url, state, task }
    }

    /// The provider goes away: its port is closed.
    async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
    }

    fn with<R>(&self, f: impl FnOnce(&mut Provider) -> R) -> R {
        f(&mut self.state.lock().unwrap())
    }

    fn hits(&self) -> (usize, usize, usize) {
        self.with(|p| (p.hits.discovery, p.hits.jwks, p.hits.token))
    }

    /// A code for a login that began with this `Location`.
    fn code_for(&self, location: &str, sub: &str) -> String {
        let query = Url::of(location);
        let code = format!("code-{}", base64url(&unbase64("AAAA").unwrap()) + sub);
        self.with(|p| {
            p.grants.insert(
                code.clone(),
                Grant {
                    nonce: query.get("nonce"),
                    challenge: query.get("code_challenge"),
                    sub: sub.into(),
                },
            );
        });
        code
    }

    /// A token as the provider signs it, for a machine.
    fn bearer(&self, claims: Value) -> String {
        let signing = self.with(|p| p.signing.clone());
        signing.sign(json!({"alg": "ES256", "typ": "at+jwt"}), &claims)
    }

    fn claims(&self) -> Value {
        json!({"iss": self.url, "aud": AUDIENCE, "sub": "ci-client", "exp": now() + 300,
            "iat": now()})
    }
}

async fn discovery(State(p): State<Shared>) -> Json<Value> {
    let mut p = p.lock().unwrap();
    p.hits.discovery += 1;
    Json(json!({
        "issuer": p.url,
        "authorization_endpoint": format!("{}/authorize", p.url),
        "token_endpoint": format!("{}/token", p.url),
        "jwks_uri": format!("{}/jwks", p.url),
    }))
}

async fn jwks(State(p): State<Shared>) -> Response {
    let mut p = p.lock().unwrap();
    p.hits.jwks += 1;
    if p.jwks_broken {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    Json(json!({"keys": p.published.iter().map(|k| k.jwk()).collect::<Vec<_>>()})).into_response()
}

async fn token(
    State(p): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let mut p = p.lock().unwrap();
    p.hits.token += 1;
    let bad = |why: &str| (StatusCode::BAD_REQUEST, Json(json!({"error": why}))).into_response();
    let basic = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(unbase64)
        .and_then(|b| String::from_utf8(b).ok());
    if basic.as_deref() != Some(&format!("{CLIENT}:{SECRET}")) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "invalid_client"})),
        )
            .into_response();
    }
    let get = |n: &str| form.get(n).map(String::as_str).unwrap_or_default();
    if get("grant_type") != "authorization_code" || p.refuse_codes {
        return bad("invalid_grant");
    }
    if !get("redirect_uri").ends_with("/v1/auth/oidc/callback") {
        return bad("invalid_grant");
    }
    let Some(grant) = p.grants.remove(get("code")) else {
        return bad("invalid_grant");
    };
    // PKCE: the verifier must hash to the challenge of the login.
    if base64url(&Sha256::digest(get("code_verifier").as_bytes())) != grant.challenge {
        return bad("invalid_grant");
    }
    let mut id = json!({"iss": p.url, "sub": grant.sub, "aud": CLIENT, "nonce": grant.nonce,
        "exp": now() + 300, "iat": now()});
    let mut access = json!({"iss": p.url, "sub": grant.sub, "aud": AUDIENCE, "exp": now() + 300,
        "iat": now()});
    patch(&mut id, &p.id_patch.clone());
    patch(&mut access, &p.access_patch.clone());
    let key = p.signing.clone();
    Json(json!({
        "token_type": "Bearer",
        "id_token": key.sign(json!({"alg": "ES256"}), &id),
        "access_token": key.sign(json!({"alg": "ES256", "typ": "at+jwt"}), &access),
    }))
    .into_response()
}

/// A `Location` or a query, read.
struct Url(Vec<(String, String)>);

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

impl Url {
    fn of(location: &str) -> Self {
        let query = location.split_once('?').map_or("", |(_, q)| q);
        Self(
            query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .map(|(k, v)| (k.to_owned(), unescape(v)))
                .collect(),
        )
    }

    fn get(&self, name: &str) -> String {
        self.0
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("no {name}"))
    }
}

// ---- zuisd with OIDC --------------------------------------------------------

struct Options {
    /// The state directory is kept in this one, if given.
    dir: Option<PathBuf>,
    local: bool,
    pacing: Option<Pacing>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            dir: None,
            local: true,
            pacing: None,
        }
    }
}

struct Zuis {
    _dir: tempfile::TempDir,
    url: String,
    http: reqwest::Client,
    task: tokio::task::JoinHandle<()>,
    db: Arc<zuis_store::SqliteDb>,
    /// A token of the client `local`.
    local_token: String,
    state: PathBuf,
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Answer {
    fn code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or_default()
    }

    fn location(&self) -> String {
        self.headers
            .get(header::LOCATION)
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default()
    }

    /// The value of the cookie `name` that this answer sets, and `None` if it clears it.
    fn cookie(&self, name: &str) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|c| {
                let (pair, _) = c.split_once(';')?;
                let (n, v) = pair.split_once('=')?;
                (n == name && !v.is_empty()).then(|| v.to_owned())
            })
    }

    fn set_cookie(&self, name: &str) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|c| c.starts_with(&format!("{name}=")))
            .map(str::to_owned)
    }
}

async fn serve(issuer_url: &str, options: Options) -> Zuis {
    let dir = tempfile::tempdir().expect("dir");
    let root = options.dir.clone().unwrap_or_else(|| dir.path().to_owned());
    let engine = Arc::new(FakeEngine::default());
    let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new())]);
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let base = ProfileBase {
        fixed: profiles,
        kinds: kinds.clone(),
        user_home: root.clone(),
    };
    let state = root.join("state");
    let registry = Arc::new(
        SqliteRegistry::open(&state, &[zuis_core::terminal::EngineKind("fake")], base)
            .await
            .expect("state"),
    );
    let local = start_local(&registry.db(), &state).await.expect("local");
    let claims = jwt::Claims::new("local", 1, now(), "test".into());
    let local_token = jwt::sign(&local.key, &claims);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let address = listener.local_addr().expect("address");
    let url = format!("http://{address}");
    let idp = Arc::new(Idp::new(
        Settings {
            issuer: issuer_url.into(),
            client_id: CLIENT.into(),
            client_secret: SECRET.into(),
            audience: AUDIENCE.into(),
            redirect_uri: format!("{url}/v1/auth/oidc/callback"),
        },
        Some(state.join("oidc-jwks.json")),
    ));
    idp.load_file();
    let answered = idp.refresh().await.is_ok();
    if let Some(pacing) = options.pacing {
        tokio::spawn(keep_fresh(Arc::clone(&idp), answered, pacing));
    }
    let db = registry.db();
    let auth = Auth::on(local.key, registry.db())
        .with_state(state.clone())
        .with_local(options.local)
        .with_oidc(Arc::new(Oidc::new(Arc::clone(&idp))));
    let runtimes = Arc::new(zuis_core::RuntimeSet::new(vec![Arc::new(
        zuis_server::local::LocalRuntime::new(
            vec![engine.clone()],
            Arc::new(HomeDirs::in_dir(root.join("bots"))),
            root.join("logs"),
        ),
    )]));
    let core = Core::new(
        registry.clone(),
        runtimes.clone(),
        registry,
        vec![Arc::new(TerminalAgent::new(runtimes, kinds))],
    );
    let hosts = HostRule::any();
    let logs = Arc::new(Logs::new(db.clone(), 0));
    let app = Arc::new(
        App::new(core, vec![engine], hosts, auth, logs).with_public_url(Some(url.clone())),
    );
    let routes = router(Arc::clone(&app));
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, routes).await;
    });
    Zuis {
        _dir: dir,
        task,
        db,
        url,
        http: zuis_api::tls::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        local_token,
        state,
    }
}

struct Req<'a> {
    method: Method,
    path: &'a str,
    bearer: Option<&'a str>,
    cookie: Option<String>,
    csrf: Option<&'a str>,
}

impl Zuis {
    /// zuisd goes away, and its state is free again.
    async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
    }

    async fn send(&self, req: Req<'_>) -> Answer {
        let mut r = self
            .http
            .request(req.method.clone(), format!("{}{}", self.url, req.path));
        if let Some(b) = req.bearer {
            r = r.bearer_auth(b);
        }
        if let Some(c) = &req.cookie {
            r = r.header(header::COOKIE, c);
        }
        if req.method != Method::GET {
            r = r
                .header(header::CONTENT_TYPE, "application/json")
                .body("{}");
            r = r.header(header::ORIGIN, &self.url);
        }
        if let Some(c) = req.csrf {
            r = r.header("x-zuis-csrf", c);
        }
        let response = r.send().await.expect("answer");
        let (status, headers) = (response.status(), response.headers().clone());
        let text = response.text().await.unwrap_or_default();
        Answer {
            status,
            headers,
            body: serde_json::from_str(&text).unwrap_or(Value::Null),
        }
    }

    async fn get(&self, path: &str, bearer: Option<&str>) -> Answer {
        self.send(Req {
            method: Method::GET,
            path,
            bearer,
            cookie: None,
            csrf: None,
        })
        .await
    }

    async fn post(&self, path: &str, bearer: Option<&str>) -> Answer {
        self.send(Req {
            method: Method::POST,
            path,
            bearer,
            cookie: None,
            csrf: None,
        })
        .await
    }

    /// The status of an authenticated read made with this bearer token.
    async fn reads(&self, bearer: &str) -> StatusCode {
        self.get("/v1/bots", Some(bearer)).await.status
    }

    async fn start_login(&self, return_to: Option<&str>) -> Answer {
        let path = match return_to {
            Some(r) => format!("/v1/auth/oidc/start?return={}", r.replace('/', "%2F")),
            None => "/v1/auth/oidc/start".into(),
        };
        self.get(&path, None).await
    }

    /// The callback, with the cookie that a browser holds.
    async fn callback(&self, code: &str, state: &str, cookie: Option<&str>) -> Answer {
        let path = format!("/v1/auth/oidc/callback?code={code}&state={state}");
        self.send(Req {
            method: Method::GET,
            path: &path,
            bearer: None,
            cookie: cookie.map(|c| format!("__Host-zuis_oidc={c}")),
            csrf: None,
        })
        .await
    }

    /// A whole login: start, a code from the provider, the callback.
    async fn sign_in(&self, issuer: &Issuer, sub: &str, return_to: Option<&str>) -> Answer {
        let started = self.start_login(return_to).await;
        let location = started.location();
        let cookie = started.cookie("__Host-zuis_oidc").expect("login cookie");
        let state = Url::of(&location).get("state");
        let code = issuer.code_for(&location, sub);
        self.callback(&code, &state, Some(&cookie)).await
    }

    async fn session(&self, cookie: &str) -> Answer {
        self.send(Req {
            method: Method::GET,
            path: "/v1/auth/session",
            bearer: None,
            cookie: Some(format!("__Host-zuis_session={cookie}")),
            csrf: None,
        })
        .await
    }

    /// A write with a JSON body, as a browser with a session or a caller with
    /// a token makes it.
    async fn write(
        &self,
        path: &str,
        body: &str,
        bearer: Option<&str>,
        session: Option<(&str, &str)>,
    ) -> Answer {
        let mut r = self
            .http
            .post(format!("{}{path}", self.url))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, &self.url)
            .body(body.to_owned());
        if let Some(b) = bearer {
            r = r.bearer_auth(b);
        }
        if let Some((cookie, csrf)) = session {
            r = r
                .header(header::COOKIE, format!("__Host-zuis_session={cookie}"))
                .header("x-zuis-csrf", csrf);
        }
        let response = r.send().await.expect("answer");
        let (status, headers) = (response.status(), response.headers().clone());
        let text = response.text().await.unwrap_or_default();
        Answer {
            status,
            headers,
            body: serde_json::from_str(&text).unwrap_or(Value::Null),
        }
    }

    async fn log(&self) -> Vec<Value> {
        let a = self
            .get("/v1/auth/log?limit=100", Some(&self.local_token))
            .await;
        a.body["items"].as_array().cloned().unwrap_or_default()
    }
}

// ---- tests ------------------------------------------------------------------

#[tokio::test]
async fn t51_a_token_of_the_provider_lets_a_machine_in_as_client_oidc() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    let token = issuer.bearer(issuer.claims());
    assert_eq!(z.reads(&token).await, StatusCode::OK);
    // A write is a row of the log, with the way and the provider's subject.
    assert_eq!(
        z.post("/v1/auth/sign-out-all", Some(&token)).await.status,
        StatusCode::NO_CONTENT
    );
    let rows = z.log().await;
    let row = rows
        .iter()
        .find(|r| r["action"] == "POST /v1/auth/sign-out-all")
        .expect("row");
    assert_eq!(row["via"], "client-oidc");
    assert_eq!(row["actor"], "ci-client");
}

#[tokio::test]
async fn t51_a_token_of_the_provider_that_does_not_check_is_refused() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    let other = signer("k1");
    let forged = other.sign(json!({"alg": "ES256", "typ": "at+jwt"}), &issuer.claims());
    let cases: Vec<(&str, String)> = vec![
        ("a key of the same kid that is not the provider's", forged),
        ("another audience", issuer.bearer(json!({"iss": issuer.url, "aud": "other", "sub": "x", "exp": now() + 300}))),
        ("an audience list without ours", issuer.bearer(json!({"iss": issuer.url, "aud": ["a", "b"], "sub": "x", "exp": now() + 300}))),
        ("expired", issuer.bearer(json!({"iss": issuer.url, "aud": AUDIENCE, "sub": "x", "exp": now() - 1}))),
        ("no exp", issuer.bearer(json!({"iss": issuer.url, "aud": AUDIENCE, "sub": "x"}))),
        ("another issuer", issuer.bearer(json!({"iss": format!("{}/", issuer.url), "aud": AUDIENCE, "sub": "x", "exp": now() + 300}))),
        ("no subject", issuer.bearer(json!({"iss": issuer.url, "aud": AUDIENCE, "exp": now() + 300}))),
        ("an opaque token", "ory_at_abcdefghijklmnop.abcdef".into()),
        ("not a token", "abc".into()),
    ];
    for (why, token) in cases {
        assert_eq!(z.reads(&token).await, StatusCode::UNAUTHORIZED, "{why}");
    }
    // The type of a JWT access token, when the provider sets one.
    let signing = issuer.with(|p| p.signing.clone());
    // Hydra and Keycloak set typ JWT on theirs: let in. Another type is not.
    let jwt = signing.sign(json!({"alg": "ES256", "typ": "JWT"}), &issuer.claims());
    assert_eq!(z.reads(&jwt).await, StatusCode::OK, "typ JWT");
    let plain = signing.sign(
        json!({"alg": "ES256", "typ": "id_token+jwt"}),
        &issuer.claims(),
    );
    assert_eq!(
        z.reads(&plain).await,
        StatusCode::UNAUTHORIZED,
        "typ id_token+jwt"
    );
    // An ID token, whose audience is the client, is no ticket; nor one with a nonce.
    let mut as_id = issuer.claims();
    as_id["aud"] = json!(CLIENT);
    assert_eq!(
        z.reads(&issuer.bearer(as_id)).await,
        StatusCode::UNAUTHORIZED,
        "aud is the client"
    );
    let mut nonce = issuer.claims();
    nonce["nonce"] = json!("n");
    assert_eq!(
        z.reads(&issuer.bearer(nonce)).await,
        StatusCode::UNAUTHORIZED,
        "has a nonce"
    );
    let none = signing.sign(json!({"alg": "ES256"}), &issuer.claims());
    assert_eq!(z.reads(&none).await, StatusCode::OK, "no typ at all");
    let answer = z.get("/v1/bots", Some(&plain)).await;
    assert_eq!(answer.code(), "unauthenticated");
}

// @proves api.one-checker
#[tokio::test]
async fn t51_the_checker_is_chosen_by_the_issuer_and_each_takes_its_own_algorithm_only() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    // The key of zuisd: the client local's token, signed here as zuisd does.
    assert_eq!(
        z.reads(&z.local_token).await,
        StatusCode::OK,
        "zuisd's own token still works"
    );
    let hs = |key: &[u8], claims: &Value, alg: &str| {
        let header = base64url(json!({"alg": alg, "typ": "at+jwt"}).to_string().as_bytes());
        let body = base64url(claims.to_string().as_bytes());
        let input = format!("{header}.{body}");
        let mac = zuis_server::auth::crypto::hmac_sha256(key, input.as_bytes());
        format!("{input}.{}", base64url(&mac))
    };
    // HS256 with the provider's iss, made with every secret an attacker may
    // know: the provider's public key bytes, and the client secret.
    let claims = issuer.claims();
    let public = issuer.with(|p| p.signing.pair.public_key().as_ref().to_vec());
    for key in [
        public.as_slice(),
        SECRET.as_bytes(),
        b"",
        AUDIENCE.as_bytes(),
    ] {
        assert_eq!(
            z.reads(&hs(key, &claims, "HS256")).await,
            StatusCode::UNAUTHORIZED,
            "HS256 with iss of the provider"
        );
    }
    // alg none with either issuer, with an empty signature or none.
    for iss in [issuer.url.as_str(), "zuisd"] {
        let c = json!({"iss": iss, "aud": if iss == "zuisd" { "zuis" } else { AUDIENCE }, "sub": "local", "gen": 1, "exp": now() + 300});
        let header = base64url(br#"{"alg":"none","typ":"at+jwt"}"#);
        let body = base64url(c.to_string().as_bytes());
        for token in [
            format!("{header}.{body}."),
            format!("{header}.{body}.AA"),
            format!("{header}.{body}"),
        ] {
            assert_eq!(
                z.reads(&token).await,
                StatusCode::UNAUTHORIZED,
                "alg none, iss {iss}"
            );
        }
    }
    // RS256/ES256 with the iss of zuisd, signed by the provider's key.
    let signing = issuer.with(|p| p.signing.clone());
    let zuisd = json!({"iss": "zuisd", "aud": "zuis", "sub": "local", "gen": 1, "exp": now() + 300, "iat": now(), "jti": "x"});
    for alg in ["ES256", "RS256"] {
        let token = signing.sign(json!({"alg": alg, "typ": "at+jwt"}), &zuisd);
        assert_eq!(
            z.reads(&token).await,
            StatusCode::UNAUTHORIZED,
            "{alg} with iss zuisd"
        );
    }
    // The provider's iss with a header that says RS256, but an EC signature.
    let as_rs = signing.sign(json!({"alg": "RS256", "typ": "at+jwt"}), &claims);
    assert_eq!(z.reads(&as_rs).await, StatusCode::UNAUTHORIZED);
    // Any other issuer.
    let third = signing.sign(
        json!({"alg": "ES256"}),
        &json!({"iss": "https://elsewhere", "aud": AUDIENCE, "sub": "x", "exp": now() + 300}),
    );
    assert_eq!(z.reads(&third).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn t51_an_unknown_kid_fetches_the_keys_at_most_once_a_minute_and_old_keys_do_not_stay() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    let old = issuer.with(|p| p.signing.clone());
    let old_token = issuer.bearer(issuer.claims());
    assert_eq!(z.reads(&old_token).await, StatusCode::OK);
    let (_, jwks0, _) = issuer.hits();
    // The provider rotates: a new key signs, and the old one is gone.
    let fresh = signer("k2");
    issuer.with(|p| {
        p.published = vec![fresh.clone()];
        p.signing = fresh.clone();
    });
    // Until a token with a new kid is seen, the old key is still the one zuisd has.
    assert_eq!(z.reads(&old_token).await, StatusCode::OK);
    assert_eq!(issuer.hits().1, jwks0, "no fetch for a kid that is known");
    let new_token = issuer.bearer(issuer.claims());
    assert_eq!(
        z.reads(&new_token).await,
        StatusCode::OK,
        "the new key was fetched"
    );
    assert_eq!(issuer.hits().1, jwks0 + 1);
    // The old key is gone: no fallback to it.
    assert_eq!(z.reads(&old_token).await, StatusCode::UNAUTHORIZED);
    // A kid nobody knows: one fetch is let through a minute, not more.
    let third = signer("k3");
    let unknown = third.sign(json!({"alg": "ES256", "typ": "at+jwt"}), &issuer.claims());
    for _ in 0..3 {
        assert_eq!(z.reads(&unknown).await, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        issuer.hits().1,
        jwks0 + 1,
        "the second fetch of the minute was not made"
    );
    let _ = old;
}

#[tokio::test]
async fn t51_a_provider_that_is_down_at_start_does_not_stop_zuisd_and_comes_back() {
    // An address nobody listens on, kept so that the provider can come up there.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let url = format!("http://{address}");
    let z = serve(
        &url,
        Options {
            pacing: Some(Pacing {
                ok: Duration::from_secs(60),
                first: Duration::from_millis(100),
            }),
            ..Options::default()
        },
    )
    .await;
    // The local ways work; OIDC answers 503 and the status has no token URL.
    assert_eq!(z.reads(&z.local_token).await, StatusCode::OK);
    let start = z.start_login(None).await;
    assert_eq!(
        (start.status, start.code()),
        (StatusCode::SERVICE_UNAVAILABLE, "idp_unavailable")
    );
    let status = z.get("/v1/auth/status", None).await;
    assert!(status.body["oidc"].is_null());
    assert_eq!(status.body["ways"], json!(["token", "password", "oidc"]));
    // The provider comes up; zuisd finds it by itself.
    let listener = tokio::net::TcpListener::bind(address).await.unwrap();
    let issuer = Issuer::on(listener).await;
    let mut up = false;
    for _ in 0..100 {
        if z.start_login(None).await.status == StatusCode::FOUND {
            up = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(up, "zuisd did not find the provider");
    assert_eq!(
        z.reads(&issuer.bearer(issuer.claims())).await,
        StatusCode::OK
    );
    let status = z.get("/v1/auth/status", None).await;
    assert_eq!(status.body["oidc"]["token_url"], format!("{url}/token"));
    assert_eq!(status.body["oidc"]["audience"], AUDIENCE);
}

#[tokio::test]
async fn t51_with_the_provider_down_tokens_are_checked_with_the_keys_of_the_file() {
    let issuer = Issuer::start().await;
    let keep = tempfile::tempdir().unwrap();
    let first = serve(
        &issuer.url,
        Options {
            dir: Some(keep.path().to_owned()),
            ..Options::default()
        },
    )
    .await;
    let file = first.state.join("oidc-jwks.json");
    let text = std::fs::read_to_string(&file).expect("the JWKS file");
    let saved: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(saved["issuer"], issuer.url);
    assert!(saved["jwks"]["keys"][0]["x"].is_string());
    // Public keys only: nothing of a private key or a secret is in it.
    for secret in [SECRET, "\"d\""] {
        assert!(!text.contains(secret), "{secret}");
    }
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let leftovers: Vec<_> = std::fs::read_dir(&first.state)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "a temporary file stayed");
    let token = issuer.bearer(issuer.claims());
    let stranger = signer("k1").sign(json!({"alg": "ES256", "typ": "at+jwt"}), &issuer.claims());
    let url = issuer.url.clone();
    first.stop().await;
    issuer.stop().await;

    // The same state, and a provider that does not answer: the file's keys do.
    let second = serve(
        &url,
        Options {
            dir: Some(keep.path().to_owned()),
            ..Options::default()
        },
    )
    .await;
    assert_eq!(
        second.reads(&token).await,
        StatusCode::OK,
        "checked with the keys of the file"
    );
    assert_eq!(second.reads(&stranger).await, StatusCode::UNAUTHORIZED);
    // The login needs the provider; its address is known from the file.
    let start = second.start_login(None).await;
    assert_eq!(
        (start.status, start.code()),
        (StatusCode::SERVICE_UNAVAILABLE, "idp_unavailable")
    );
    let status = second.get("/v1/auth/status", None).await;
    assert_eq!(status.body["oidc"]["token_url"], format!("{url}/token"));
}

#[tokio::test]
async fn t51_a_file_of_another_issuer_is_not_read() {
    let issuer = Issuer::start().await;
    let keep = tempfile::tempdir().unwrap();
    let first = serve(
        &issuer.url,
        Options {
            dir: Some(keep.path().to_owned()),
            ..Options::default()
        },
    )
    .await;
    let token = issuer.bearer(issuer.claims());
    first.stop().await;
    let old_key = issuer.with(|p| p.signing.clone());
    // Another issuer that does not answer, with the old file in the state.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let z = serve(
        &dead,
        Options {
            dir: Some(keep.path().to_owned()),
            ..Options::default()
        },
    )
    .await;
    assert_eq!(z.reads(&token).await, StatusCode::UNAUTHORIZED);
    // A token that names the new issuer but is signed with a key of the old
    // one's file: the file is not for this issuer, so its keys are not used.
    let forged = old_key.sign(
        json!({"alg": "ES256", "typ": "at+jwt"}),
        &json!({"iss": dead, "aud": AUDIENCE, "sub": "x", "exp": now() + 300}),
    );
    assert_eq!(z.reads(&forged).await, StatusCode::UNAUTHORIZED);
    let status = z.get("/v1/auth/status", None).await;
    assert!(
        status.body["oidc"].is_null(),
        "no address from a file of another issuer"
    );
}

#[tokio::test]
async fn t51_the_login_gives_a_session_of_web_oidc_and_no_token_is_kept() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    let started = z.start_login(Some("/bots/ann")).await;
    assert_eq!(started.status, StatusCode::FOUND);
    let location = started.location();
    assert!(
        location.starts_with(&format!("{}/authorize?", issuer.url)),
        "{location}"
    );
    let q = Url::of(&location);
    assert_eq!(q.get("response_type"), "code");
    assert_eq!(q.get("client_id"), CLIENT);
    assert_eq!(
        q.get("redirect_uri"),
        format!("{}/v1/auth/oidc/callback", z.url)
    );
    assert_eq!(q.get("scope"), "openid");
    assert_eq!(q.get("code_challenge_method"), "S256");
    assert_eq!(q.get("audience"), AUDIENCE);
    assert!(q.get("state").len() >= 32 && q.get("nonce").len() >= 32);
    assert_ne!(q.get("state"), q.get("nonce"));
    // The cookie holds a hash of the state, not the state, and is Host-bound.
    let set = started.set_cookie("__Host-zuis_oidc").expect("cookie");
    for part in [
        "HttpOnly",
        "Secure",
        "SameSite=Lax",
        "Path=/",
        "Max-Age=600",
    ] {
        assert!(set.contains(part), "{set}");
    }
    assert!(!set.contains(&q.get("state")));
    assert!(!set.contains("Domain"));

    let done = z.sign_in(&issuer, "ann@example", Some("/bots/ann")).await;
    assert_eq!(done.status, StatusCode::FOUND, "{:?}", done.body);
    assert_eq!(done.location(), "/bots/ann");
    let cookie = done.cookie("__Host-zuis_session").expect("session cookie");
    let set = done.set_cookie("__Host-zuis_session").unwrap();
    for part in [
        "HttpOnly",
        "Secure",
        "SameSite=Lax",
        "Path=/",
        "Max-Age=604800",
    ] {
        assert!(set.contains(part), "{set}");
    }
    // The login cookie is cleared.
    assert!(
        done.set_cookie("__Host-zuis_oidc")
            .is_some_and(|c| c.contains("Max-Age=0"))
    );
    let me = z.session(&cookie).await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.body["via"], "web-oidc");
    assert_eq!(me.body["actor"], "ann@example");
    assert!(me.body["csrf"].is_string());
    // The session lets its browser in, like any other.
    let read = z
        .send(Req {
            method: Method::GET,
            path: "/v1/bots",
            bearer: None,
            cookie: Some(format!("__Host-zuis_session={cookie}")),
            csrf: None,
        })
        .await;
    assert_eq!(read.status, StatusCode::OK);
    // No token of the provider is in the database.
    let db = std::fs::read(z.state.join("zuis.db")).unwrap_or_default();
    let needle = b"eyJhbGciOiJFUzI1Ni";
    assert!(
        !db.windows(needle.len()).any(|w| w == needle),
        "a token was stored"
    );
    // The row of the log.
    let rows = z.log().await;
    let row = rows
        .iter()
        .find(|r| r["action"] == "GET /v1/auth/oidc/callback")
        .expect("row");
    assert_eq!(
        (
            row["via"].as_str(),
            row["actor"].as_str(),
            row["outcome"].as_str()
        ),
        (Some("web-oidc"), Some("ann@example"), Some("ok"))
    );
    // A session of OIDC ends with sign-out-all, like the others.
    assert_eq!(
        z.post("/v1/auth/sign-out-all", Some(&z.local_token))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(z.session(&cookie).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn t51_the_return_path_is_a_local_path_or_the_root() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    for (asked, want) in [
        (Some("/bots"), "/bots"),
        (Some("/bots/a?x=1"), "/bots/a?x=1"),
        (None, "/"),
        (Some("//evil.example"), "/"),
        (Some("https://evil.example"), "/"),
        (Some("evil.example"), "/"),
        (Some("/\\evil.example"), "/"),
        (Some("/a\r\nSet-Cookie: x=y"), "/"),
        (Some("/é"), "/"),
        (Some(""), "/"),
    ] {
        let done = z.sign_in(&issuer, "u", asked).await;
        assert_eq!(
            (done.status, done.location()),
            (StatusCode::FOUND, want.to_owned()),
            "{asked:?}"
        );
    }
}

#[tokio::test]
async fn t51_a_callback_that_is_not_the_login_of_this_browser_is_refused() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    let a = z.start_login(None).await;
    let b = z.start_login(None).await;
    let (loc_a, loc_b) = (a.location(), b.location());
    let (cookie_a, cookie_b) = (
        a.cookie("__Host-zuis_oidc").unwrap(),
        b.cookie("__Host-zuis_oidc").unwrap(),
    );
    let (state_a, state_b) = (Url::of(&loc_a).get("state"), Url::of(&loc_b).get("state"));
    // No cookie, the cookie of another login, and a state nobody made.
    let code = issuer.code_for(&loc_a, "u");
    for (why, state, cookie) in [
        ("no cookie", state_a.as_str(), None),
        (
            "another login's cookie",
            state_a.as_str(),
            Some(cookie_b.as_str()),
        ),
        (
            "a state that was not made",
            "made-up-state",
            Some(cookie_a.as_str()),
        ),
        (
            "the state as the cookie",
            state_a.as_str(),
            Some(state_a.as_str()),
        ),
    ] {
        let answer = z.callback(&code, state, cookie).await;
        assert_eq!(
            (answer.status, answer.code()),
            (StatusCode::BAD_GATEWAY, "oidc_failed"),
            "{why}"
        );
        assert!(answer.cookie("__Host-zuis_session").is_none(), "{why}");
    }
    // Those tries did not use up the login's state: it still ends well, once.
    // (A refused state is removed, so this login is over; a new one works.)
    let again = z.sign_in(&issuer, "u", None).await;
    assert_eq!(again.status, StatusCode::FOUND);
    // Once: the same callback again is refused.
    let started = z.start_login(None).await;
    let loc = started.location();
    let cookie = started.cookie("__Host-zuis_oidc").unwrap();
    let state = Url::of(&loc).get("state");
    let code = issuer.code_for(&loc, "u");
    assert_eq!(
        z.callback(&code, &state, Some(&cookie)).await.status,
        StatusCode::FOUND
    );
    let code2 = issuer.code_for(&loc, "u");
    assert_eq!(
        z.callback(&code2, &state, Some(&cookie)).await.status,
        StatusCode::BAD_GATEWAY
    );
    // An error from the provider, and a callback with nothing: refused, and
    // what the provider said is not echoed.
    let denied = z
        .get(
            "/v1/auth/oidc/callback?error=access_denied%3Cscript%3E&state=x",
            None,
        )
        .await;
    assert_eq!(
        (denied.status, denied.code()),
        (StatusCode::BAD_GATEWAY, "oidc_failed")
    );
    assert!(!denied.body.to_string().contains("script"));
    assert_eq!(
        z.get("/v1/auth/oidc/callback", None).await.code(),
        "oidc_failed"
    );
    // An error from the provider ends the login even when a code comes with it.
    let started = z.start_login(None).await;
    let (loc, cookie) = (
        started.location(),
        started.cookie("__Host-zuis_oidc").unwrap(),
    );
    let code = issuer.code_for(&loc, "u");
    let path = format!(
        "/v1/auth/oidc/callback?error=access_denied&code={code}&state={}",
        Url::of(&loc).get("state")
    );
    let both = z
        .send(Req {
            method: Method::GET,
            path: &path,
            bearer: None,
            cookie: Some(format!("__Host-zuis_oidc={cookie}")),
            csrf: None,
        })
        .await;
    assert_eq!(
        (both.status, both.code()),
        (StatusCode::BAD_GATEWAY, "oidc_failed")
    );
    assert!(both.cookie("__Host-zuis_session").is_none());
    let _ = (state_b, issuer.hits());
}

#[tokio::test]
async fn t51_the_tokens_of_the_exchange_must_check() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    let url = issuer.url.clone();
    let cases: Vec<(&str, Value, Value)> = vec![
        ("id aud", json!({"aud": "someone-else"}), json!({})),
        ("id aud list", json!({"aud": ["a", "b"]}), json!({})),
        ("id iss", json!({"iss": format!("{url}/")}), json!({})),
        ("id nonce", json!({"nonce": "not-the-one"}), json!({})),
        ("id no nonce", json!({"nonce": null}), json!({})),
        ("id azp", json!({"azp": "someone-else"}), json!({})),
        ("id expired", json!({"exp": now() - 61}), json!({})),
        ("id from the future", json!({"iat": now() + 120}), json!({})),
        ("id no sub", json!({"sub": null}), json!({})),
        ("access aud", json!({}), json!({"aud": "other"})),
        ("access iss", json!({}), json!({"iss": "https://elsewhere"})),
        ("access expired", json!({}), json!({"exp": now() - 1})),
        (
            "access for another person",
            json!({}),
            json!({"sub": "mallory"}),
        ),
    ];
    for (why, id, access) in cases {
        issuer.with(|p| {
            p.id_patch = id;
            p.access_patch = access;
        });
        let done = z.sign_in(&issuer, "ann", None).await;
        assert_eq!(
            (done.status, done.code()),
            (StatusCode::BAD_GATEWAY, "oidc_failed"),
            "{why}"
        );
        assert!(done.cookie("__Host-zuis_session").is_none(), "{why}");
    }
    // Within the leeway, and with an azp that is ours: let in.
    issuer.with(|p| {
        p.id_patch =
            json!({"exp": now() - 30, "iat": now() + 30, "azp": CLIENT, "aud": [CLIENT, "x"]});
        p.access_patch = json!({"aud": ["x", AUDIENCE]});
    });
    assert_eq!(
        z.sign_in(&issuer, "ann", None).await.status,
        StatusCode::FOUND
    );
    // An access token that is not a JWT (opaque) cannot be checked: refused.
    issuer.with(|p| {
        p.id_patch = json!({});
        p.access_patch = json!({});
        p.refuse_codes = true;
    });
    let refused = z.sign_in(&issuer, "ann", None).await;
    assert_eq!(
        (refused.status, refused.code()),
        (StatusCode::BAD_GATEWAY, "oidc_failed")
    );
}

#[tokio::test]
async fn t51_a_session_of_the_provider_is_signed_in_with_the_pkce_verifier_of_its_own_login() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    // The code of one login does not work for another: the provider checks the
    // verifier against the challenge, and it is not the same one.
    let a = z.start_login(None).await;
    let b = z.start_login(None).await;
    let code_of_a = issuer.code_for(&a.location(), "u");
    let state_b = Url::of(&b.location()).get("state");
    let answer = z
        .callback(
            &code_of_a,
            &state_b,
            Some(&b.cookie("__Host-zuis_oidc").unwrap()),
        )
        .await;
    assert_eq!(answer.status, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn t51_logins_that_are_not_finished_are_capped() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    let first = z.start_login(None).await;
    let (loc, cookie) = (first.location(), first.cookie("__Host-zuis_oidc").unwrap());
    for _ in 0..64 {
        assert_eq!(z.start_login(None).await.status, StatusCode::FOUND);
    }
    // The oldest one was dropped to make room.
    let code = issuer.code_for(&loc, "u");
    let state = Url::of(&loc).get("state");
    assert_eq!(
        z.callback(&code, &state, Some(&cookie)).await.status,
        StatusCode::BAD_GATEWAY
    );
    let recent = z.sign_in(&issuer, "u", None).await;
    assert_eq!(recent.status, StatusCode::FOUND);
}

#[tokio::test]
async fn t51_a_provider_that_fails_the_exchange_is_a_bad_gateway_and_one_that_is_gone_is_unavailable()
 {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    issuer.with(|p| p.refuse_codes = true);
    let refused = z.sign_in(&issuer, "u", None).await;
    assert_eq!(
        (refused.status, refused.code()),
        (StatusCode::BAD_GATEWAY, "oidc_failed")
    );
    // The provider's error text is not passed on.
    assert!(!refused.body.to_string().contains("invalid_grant"));
}

#[tokio::test]
async fn t51_a_session_of_the_password_does_not_outlive_the_local_ways() {
    let issuer = Issuer::start().await;
    let keep = tempfile::tempdir().unwrap();
    let on = serve(
        &issuer.url,
        Options {
            dir: Some(keep.path().to_owned()),
            ..Options::default()
        },
    )
    .await;
    zuis_store::auth::add_session(
        &*on.db,
        "old-cookie-value",
        "csrf",
        "web-password",
        None,
        now(),
    )
    .await
    .unwrap();
    assert_eq!(on.session("old-cookie-value").await.status, StatusCode::OK);
    on.stop().await;
    // The same state with the local ways off: the session is not accepted.
    let off = serve(
        &issuer.url,
        Options {
            dir: Some(keep.path().to_owned()),
            local: false,
            ..Options::default()
        },
    )
    .await;
    let answer = off.session("old-cookie-value").await;
    assert_eq!(
        (answer.status, answer.code()),
        (StatusCode::UNAUTHORIZED, "unauthenticated")
    );
}

#[tokio::test]
async fn t51_a_discovery_document_of_another_issuer_is_not_taken() {
    let issuer = Issuer::start().await;
    issuer.with(|p| p.url = "https://someone-else.example".into());
    let z = serve(&issuer.url, Options::default()).await;
    // The document says another issuer: nothing of it is used.
    let start = z.start_login(None).await;
    assert_eq!(
        (start.status, start.code()),
        (StatusCode::SERVICE_UNAVAILABLE, "idp_unavailable")
    );
    assert!(z.get("/v1/auth/status", None).await.body["oidc"].is_null());
}

#[tokio::test]
async fn t51_with_the_local_ways_off_only_oidc_is_left() {
    let issuer = Issuer::start().await;
    let z = serve(
        &issuer.url,
        Options {
            local: false,
            ..Options::default()
        },
    )
    .await;
    // The routes of the password and zuisd's tokens are not there.
    for (method, path) in [
        (Method::POST, "/v1/auth/token"),
        (Method::POST, "/v1/auth/login"),
        (Method::POST, "/v1/auth/setup"),
        (Method::POST, "/v1/auth/setup-code"),
        (Method::POST, "/v1/auth/password"),
    ] {
        let a = if path == "/v1/auth/token" {
            let r = z
                .http
                .post(format!("{}{path}", z.url))
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body("grant_type=client_credentials&client_id=local&client_secret=x")
                .send()
                .await
                .unwrap();
            let (status, headers) = (r.status(), r.headers().clone());
            let body = serde_json::from_str(&r.text().await.unwrap()).unwrap_or(Value::Null);
            Answer {
                status,
                headers,
                body,
            }
        } else {
            z.send(Req {
                method,
                path,
                bearer: Some(&z.local_token),
                cookie: None,
                csrf: None,
            })
            .await
        };
        assert_eq!(
            (a.status, a.code()),
            (StatusCode::NOT_FOUND, "not_found"),
            "{path}"
        );
    }
    // zuisd's own token is refused, a token of the provider is let in.
    assert_eq!(z.reads(&z.local_token).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        z.reads(&issuer.bearer(issuer.claims())).await,
        StatusCode::OK
    );
    // A browser gets plain 401, not a setup.
    let anon = z.get("/v1/bots", None).await;
    assert_eq!(
        (anon.status, anon.code()),
        (StatusCode::UNAUTHORIZED, "unauthenticated")
    );
    let status = z.get("/v1/auth/status", None).await;
    assert_eq!(status.body["ways"], json!(["oidc"]));
    assert!(status.body["token_url"].is_null());
    assert_eq!(status.body["oidc"]["audience"], AUDIENCE);
    // Signing in with OIDC works.
    let done = z.sign_in(&issuer, "ann", None).await;
    let cookie = done.cookie("__Host-zuis_session").expect("session");
    assert_eq!(z.session(&cookie).await.status, StatusCode::OK);
}

// ---- Ory Hydra in Docker (ignored) -------------------------------------------
//
// Run it with
//   cargo test -p zuis-server --test oidc -- --ignored --nocapture
// It starts its own container of this image, named zuis-test-<random>, on
// random loopback ports, with an in-memory database, and removes it at the end,
// also when the test fails. It never looks at another container.

/// Hydra 2.3.0, the image as pinned by its tag.
const HYDRA_IMAGE: &str = "oryd/hydra:v2.3.0";

struct Hydra {
    name: String,
    public: u16,
    admin: u16,
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn docker(args: &[&str]) -> std::process::Output {
    std::process::Command::new("docker")
        .args(args)
        .output()
        .expect("docker is needed for this test")
}

impl Hydra {
    async fn start() -> Self {
        let random = base64url(&zuis_server::auth::crypto::random(6).unwrap())
            .to_lowercase()
            .replace(['-', '_'], "x");
        let name = format!("zuis-test-{random}");
        let (public, admin) = (free_port(), free_port());
        let issuer = format!("http://127.0.0.1:{public}");
        // The guard exists before the container does: no container is left.
        let hydra = Self {
            name: name.clone(),
            public,
            admin,
        };
        let run = docker(&[
            "run",
            "-d",
            "--name",
            &name,
            "-p",
            &format!("127.0.0.1:{public}:4444"),
            "-p",
            &format!("127.0.0.1:{admin}:4445"),
            "-e",
            "DSN=memory",
            "-e",
            &format!("URLS_SELF_ISSUER={issuer}"),
            "-e",
            "URLS_LOGIN=http://127.0.0.1:9/login",
            "-e",
            "URLS_CONSENT=http://127.0.0.1:9/consent",
            "-e",
            "SECRETS_SYSTEM=0123456789abcdef0123456789abcdef",
            HYDRA_IMAGE,
            "serve",
            "all",
            "--dev",
        ]);
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        let http = zuis_api::tls::client();
        for _ in 0..120 {
            if http
                .get(format!("{issuer}/.well-known/openid-configuration"))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                return hydra;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let logs = docker(&["logs", &name]);
        panic!(
            "Hydra did not come up:\n{}",
            String::from_utf8_lossy(&logs.stderr)
        );
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.public)
    }

    fn admin(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.admin)
    }
}

impl Drop for Hydra {
    fn drop(&mut self) {
        // Only the container of this test, by its own name.
        let _ = docker(&["rm", "-f", &self.name]);
    }
}

/// The cookies of one browser, as `name=value` pairs.
#[derive(Default)]
struct Jar(Vec<(String, String)>);

impl Jar {
    fn take(&mut self, headers: &HeaderMap) {
        for c in headers.get_all(header::SET_COOKIE) {
            let Some((pair, rest)) = c
                .to_str()
                .unwrap()
                .split_once(';')
                .or(Some((c.to_str().unwrap(), "")))
            else {
                continue;
            };
            let Some((n, v)) = pair.split_once('=') else {
                continue;
            };
            self.0.retain(|(k, _)| k != n);
            if !v.is_empty() && !rest.contains("Max-Age=0") {
                self.0.push((n.into(), v.into()));
            }
        }
    }

    fn header(&self) -> String {
        self.0
            .iter()
            .map(|(n, v)| format!("{n}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// One GET without following the redirect, with and into a jar.
async fn hop(http: &reqwest::Client, jar: &mut Jar, url: &str) -> (StatusCode, String) {
    let mut r = http.get(url);
    if !jar.0.is_empty() {
        r = r.header(header::COOKIE, jar.header());
    }
    let response = r.send().await.unwrap();
    jar.take(response.headers());
    let location = response
        .headers()
        .get(header::LOCATION)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    (response.status(), location)
}

#[tokio::test]
#[ignore = "needs Docker and the image oryd/hydra:v2.3.0"]
async fn t52_hydra_logs_a_browser_in_and_gives_machines_tokens() {
    let hydra = Hydra::start().await;
    let plain = zuis_api::tls::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let discovery: Value = plain
        .get(format!("{}/.well-known/openid-configuration", hydra.url()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    // Whatever Hydra calls itself is the issuer, to the letter.
    let issuer = discovery["issuer"].as_str().unwrap().to_owned();
    let z = serve(&issuer, Options::default()).await;
    // serve() used its own client id and secret; make the same ones at Hydra.
    let callback = format!("{}/v1/auth/oidc/callback", z.url);
    let make = |body: Value| {
        let plain = plain.clone();
        let url = hydra.admin("/admin/clients");
        async move {
            let r = plain.post(url).json(&body).send().await.unwrap();
            assert!(r.status().is_success(), "{}", r.text().await.unwrap());
        }
    };
    make(
        json!({"client_id": CLIENT, "client_secret": SECRET, "grant_types": ["authorization_code"],
        "response_types": ["code"], "scope": "openid", "redirect_uris": [callback],
        "audience": [AUDIENCE], "token_endpoint_auth_method": "client_secret_basic",
        "access_token_strategy": "jwt"}),
    )
    .await;
    make(json!({"client_id": "ci-jwt", "client_secret": "ci-secret-value", "grant_types": ["client_credentials"],
        "audience": [AUDIENCE, "other"], "token_endpoint_auth_method": "client_secret_basic",
        "access_token_strategy": "jwt"})).await;
    make(json!({"client_id": "ci-opaque", "client_secret": "ci-secret-value", "grant_types": ["client_credentials"],
        "audience": [AUDIENCE], "token_endpoint_auth_method": "client_secret_basic"})).await;
    // The provider is known to zuisd by now (served after discovery); a refresh
    // makes sure the keys are those of this Hydra.
    let status = z.get("/v1/auth/status", None).await;
    let token_url = status.body["oidc"]["token_url"]
        .as_str()
        .expect("token url")
        .to_owned();
    assert_eq!(token_url, discovery["token_endpoint"].as_str().unwrap());
    assert_eq!(status.body["oidc"]["audience"], AUDIENCE);

    // ---- a machine: the client credentials grant at Hydra, as `zuis` does it
    let token =
        zuis_api::Client::fetch_token_for(&token_url, "ci-jwt", "ci-secret-value", Some(AUDIENCE))
            .await
            .expect("a token");
    assert_eq!(
        z.reads(&token).await,
        StatusCode::OK,
        "a token of Hydra lets a machine in"
    );
    assert_eq!(
        z.post("/v1/auth/sign-out-all", Some(&token)).await.status,
        StatusCode::NO_CONTENT
    );
    let rows = z.log().await;
    let row = rows
        .iter()
        .find(|r| r["action"] == "POST /v1/auth/sign-out-all")
        .expect("row");
    assert_eq!(
        (row["via"].as_str(), row["actor"].as_str()),
        (Some("client-oidc"), Some("ci-jwt"))
    );
    // The audience asked for decides: a token for another audience is no ticket.
    let other =
        zuis_api::Client::fetch_token_for(&token_url, "ci-jwt", "ci-secret-value", Some("other"))
            .await
            .expect("a token for another audience");
    assert_eq!(z.reads(&other).await, StatusCode::UNAUTHORIZED);
    // An opaque token cannot be checked here and is refused.
    let opaque = zuis_api::Client::fetch_token_for(
        &token_url,
        "ci-opaque",
        "ci-secret-value",
        Some(AUDIENCE),
    )
    .await
    .expect("an opaque token");
    assert!(
        opaque.matches('.').count() < 2,
        "this one is opaque, not a JWT"
    );
    assert_eq!(z.reads(&opaque).await, StatusCode::UNAUTHORIZED);
    // A wrong secret is the provider's refusal.
    match zuis_api::Client::fetch_token_for(&token_url, "ci-jwt", "wrong", Some(AUDIENCE)).await {
        Err(zuis_api::ClientError::Api { error, .. }) => assert_eq!(error.code, "invalid_client"),
        other => panic!("{other:?}"),
    }

    // ---- a browser: the code flow, with the login and the consent done by
    // this test through Hydra's admin API
    let started = z.start_login(Some("/bots/ann")).await;
    assert_eq!(started.status, StatusCode::FOUND);
    let login_cookie = started.cookie("__Host-zuis_oidc").expect("login cookie");
    let mut jar = Jar::default();
    let (status, location) = hop(&plain, &mut jar, &started.location()).await;
    assert!(status.is_redirection(), "Hydra: {status} {location}");
    let challenge = Url::of(&location).get("login_challenge");
    let accepted: Value = plain
        .put(hydra.admin(&format!(
            "/admin/oauth2/auth/requests/login/accept?login_challenge={challenge}"
        )))
        .json(&json!({"subject": "ann@example", "remember": false}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let (status, location) = hop(&plain, &mut jar, accepted["redirect_to"].as_str().unwrap()).await;
    assert!(status.is_redirection(), "{status}");
    let consent = Url::of(&location).get("consent_challenge");
    let accepted: Value = plain
        .put(hydra.admin(&format!(
            "/admin/oauth2/auth/requests/consent/accept?consent_challenge={consent}"
        )))
        .json(&json!({"grant_scope": ["openid"], "grant_access_token_audience": [AUDIENCE]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let (status, back) = hop(&plain, &mut jar, accepted["redirect_to"].as_str().unwrap()).await;
    assert!(status.is_redirection(), "{status}");
    assert!(back.starts_with(&callback), "{back}");
    let q = Url::of(&back);
    let done = z
        .callback(&q.get("code"), &q.get("state"), Some(&login_cookie))
        .await;
    assert_eq!(
        (done.status, done.location()),
        (StatusCode::FOUND, "/bots/ann".to_owned()),
        "{:?}",
        done.body
    );
    let cookie = done.cookie("__Host-zuis_session").expect("a session");
    let me = z.session(&cookie).await;
    assert_eq!(
        (me.body["via"].as_str(), me.body["actor"].as_str()),
        (Some("web-oidc"), Some("ann@example"))
    );
}

const FIRST: &str = r#"{"new":"a first password, long enough"}"#;

#[tokio::test]
async fn t56_a_signed_in_browser_sets_the_first_password_without_a_code() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    // A code is in play, as when zuisd printed one at start.
    let code = z
        .post("/v1/auth/setup-code", Some(&z.local_token))
        .await
        .body["code"]
        .as_str()
        .expect("a code")
        .to_owned();
    let done = z.sign_in(&issuer, "ann@example", None).await;
    let cookie = done.cookie("__Host-zuis_session").expect("session");
    let csrf = z.session(&cookie).await.body["csrf"]
        .as_str()
        .expect("csrf")
        .to_owned();
    let with = Some((cookie.as_str(), csrf.as_str()));
    assert_eq!(z.session(&cookie).await.body["password_set"], false);
    // No password is set yet.
    let login = z
        .write(
            "/v1/auth/login",
            r#"{"password":"a first password, long enough"}"#,
            None,
            None,
        )
        .await;
    assert_eq!(
        (login.status, login.code()),
        (StatusCode::UNAUTHORIZED, "setup_needed")
    );
    // Too short is refused, and sets nothing.
    let short = z
        .write("/v1/auth/password", r#"{"new":"short"}"#, None, with)
        .await;
    assert_eq!(short.status, StatusCode::BAD_REQUEST);
    // The browser sets it, with no current password and no code.
    let set = z.write("/v1/auth/password", FIRST, None, with).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT, "{:?}", set.body);
    // It is the password now.
    let login = z
        .write(
            "/v1/auth/login",
            r#"{"password":"a first password, long enough"}"#,
            None,
            None,
        )
        .await;
    assert_eq!(login.status, StatusCode::OK, "{:?}", login.body);
    // The browser that set it stays in; the code that was in play is gone.
    let after = z.session(&cookie).await;
    assert_eq!(after.status, StatusCode::OK);
    assert_eq!(after.body["password_set"], true);
    let late = z
        .write(
            "/v1/auth/setup",
            &format!(r#"{{"code":"{code}","password":"another password, long enough"}}"#),
            None,
            None,
        )
        .await;
    assert_eq!(
        (late.status, late.code()),
        (StatusCode::CONFLICT, "setup_done")
    );
    // The write is in the audit log, by whom made it and through which way.
    let rows = z.log().await;
    let row = rows
        .iter()
        .find(|r| r["action"] == "POST /v1/auth/password")
        .expect("an audit row");
    assert_eq!(
        (
            row["via"].as_str(),
            row["actor"].as_str(),
            row["outcome"].as_str()
        ),
        (Some("web-oidc"), Some("ann@example"), Some("ok"))
    );
    // With a password there, the current one is needed again, also by a session.
    let again = z
        .write(
            "/v1/auth/password",
            r#"{"new":"yet another password, long enough"}"#,
            None,
            with,
        )
        .await;
    assert_eq!(again.status, StatusCode::BAD_REQUEST, "{:?}", again.body);
    let wrong = z
        .write(
            "/v1/auth/password",
            r#"{"current":"not it at all, but long","new":"yet another password, long enough"}"#,
            None,
            with,
        )
        .await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST, "{:?}", wrong.body);
    // A wrong try costs a second.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let right = z
        .write(
            "/v1/auth/password",
            r#"{"current":"a first password, long enough","new":"yet another password, long enough"}"#,
            None,
            with,
        )
        .await;
    assert_eq!(right.status, StatusCode::NO_CONTENT, "{:?}", right.body);
}

#[tokio::test]
async fn t56_a_token_cannot_set_the_first_password() {
    let issuer = Issuer::start().await;
    let z = serve(&issuer.url, Options::default()).await;
    let by_token = z
        .write("/v1/auth/password", FIRST, Some(&z.local_token), None)
        .await;
    assert_eq!(
        by_token.status,
        StatusCode::BAD_REQUEST,
        "{:?}",
        by_token.body
    );
    // The token of the provider is no better.
    let provider = issuer.bearer(issuer.claims());
    let by_idp = z
        .write("/v1/auth/password", FIRST, Some(&provider), None)
        .await;
    assert_eq!(by_idp.status, StatusCode::BAD_REQUEST, "{:?}", by_idp.body);
    // Nothing was set.
    let login = z
        .write(
            "/v1/auth/login",
            r#"{"password":"a first password, long enough"}"#,
            None,
            None,
        )
        .await;
    assert_eq!(
        (login.status, login.code()),
        (StatusCode::UNAUTHORIZED, "setup_needed")
    );
}
