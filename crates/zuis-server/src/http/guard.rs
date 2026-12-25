//! What a request must pass before any handler sees it (SERVER-1). With no auth,
//! these keep a web page open on the same machine from driving the bots.

use std::net::IpAddr;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::App;
use super::error::Failure;

/// Which `Host` headers are served. A page that points its own name at this
/// machine (DNS rebinding) sends that name, so names are never accepted beyond
/// `localhost`.
#[derive(Debug, Clone)]
pub struct HostRule {
    port: u16,
    listen: IpAddr,
    any_address: bool,
    /// The host of `ZUIS_PUBLIC_URL`, as a `Host` header holds it.
    public: Option<String>,
}

impl HostRule {
    /// `remote` also accepts any IP address, for a server opened to a network.
    pub fn new(listen: IpAddr, port: u16, remote: bool) -> Self {
        Self {
            port,
            listen,
            any_address: remote,
            public: None,
        }
    }

    /// Also accepts the host of `ZUIS_PUBLIC_URL` (SERVER-3): `authority` is the
    /// host, with a port only when it is not the scheme's own.
    pub fn with_public(mut self, authority: Option<String>) -> Self {
        self.public = authority;
        self
    }

    pub fn allows(&self, host: &str) -> bool {
        if self
            .public
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(host))
        {
            return true;
        }
        // The port is whatever follows the last colon outside brackets.
        let (name, port) = match host.rsplit_once(':') {
            Some((name, port)) if !port.contains(']') => (name, port.parse().ok()),
            _ => (host, Some(80)),
        };
        if port != Some(self.port) {
            return false;
        }
        if name.eq_ignore_ascii_case("localhost") {
            return true;
        }
        let address: Option<IpAddr> = match name.strip_prefix('[') {
            Some(rest) => rest
                .strip_suffix(']')
                .and_then(|v6| v6.parse().ok().map(IpAddr::V6)),
            None => name.parse().ok().map(IpAddr::V4),
        };
        address.is_some_and(|a| {
            self.any_address
                || a == self.listen
                || a == IpAddr::from([127, 0, 0, 1])
                || a == IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1])
        })
    }
}

fn is_json(value: &str) -> bool {
    let essence = value.split(';').next().unwrap_or_default();
    essence.trim().eq_ignore_ascii_case("application/json")
}

fn refusal(hosts: &HostRule, request: &Request) -> Option<Failure> {
    let header = |name| request.headers().get(name).and_then(|v| v.to_str().ok());
    if !header(header::HOST).is_some_and(|h| hosts.allows(h)) {
        return Some(Failure::new(
            StatusCode::FORBIDDEN,
            "forbidden_host",
            "this host name is not served",
        ));
    }
    // Every POST, with a body or not: a page on another site can send a plain
    // POST without asking, but not one with this content type.
    if request.method() == Method::POST {
        let form = request.uri().path() == TOKEN_PATH;
        let right = header(header::CONTENT_TYPE)
            .is_some_and(|v| if form { is_form(v) } else { is_json(v) });
        if !right {
            return Some(Failure::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                if form {
                    "this POST needs content-type application/x-www-form-urlencoded"
                } else {
                    "POST needs content-type application/json"
                },
            ));
        }
    }
    None
}

pub(super) const TOKEN_PATH: &str = "/v1/auth/token";

fn is_form(value: &str) -> bool {
    let essence = value.split(';').next().unwrap_or_default();
    essence
        .trim()
        .eq_ignore_ascii_case("application/x-www-form-urlencoded")
}

/// The routes that need no credential (SERVER-1): the web UI's files, the API
/// document, and the few that hand out credentials or say how to get one.
fn public(method: &Method, path: &str) -> bool {
    if path != "/v1" && !path.starts_with("/v1/") {
        return true;
    }
    matches!(
        (method.as_str(), path),
        ("GET", "/v1/auth/status")
            | ("POST", TOKEN_PATH)
            | ("POST", "/v1/auth/setup")
            | ("POST", "/v1/auth/login")
            | ("GET", "/v1/auth/oidc/start")
            | ("GET", "/v1/auth/oidc/callback")
    )
}

/// 401 for a request with no valid credential, unless the route is public or
/// auth is off. Sets who the caller is for what follows.
pub(super) async fn authenticate(
    State(app): State<Arc<App>>,
    mut request: Request,
    next: Next,
) -> Response {
    // With the local ways off the routes of the password and of zuisd's tokens
    // are not there, whoever asks.
    if app.auth.enabled()
        && !app.auth.local()
        && *request.method() == Method::POST
        && matches!(
            request.uri().path(),
            "/v1/auth/token"
                | "/v1/auth/login"
                | "/v1/auth/setup"
                | "/v1/auth/setup-code"
                | "/v1/auth/password"
        )
    {
        return Failure::new(StatusCode::NOT_FOUND, "not_found", "no such route").into_response();
    }
    if public(request.method(), request.uri().path()) {
        return next.run(request).await;
    }
    match app.auth.authenticate(request.headers(), true).await {
        Ok(identity) => {
            // A session is a browser's: it holds the cookie that any page can make
            // the browser send, so a write needs more than the cookie.
            if let Some(session) = &identity.session
                && !matches!(
                    *request.method(),
                    Method::GET | Method::HEAD | Method::OPTIONS
                )
                && let Err(failure) = csrf(&app, request.headers(), &session.csrf)
            {
                return failure.into_response();
            }
            let caller = identity.caller.clone();
            request.extensions_mut().insert(identity);
            request.extensions_mut().insert(caller.clone());
            super::CALLER.scope(caller, next.run(request)).await
        }
        Err(error) => {
            let mut response = Failure::from(error).into_response();
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            response
        }
    }
}

/// Whether a request that names an `Origin` names zuisd's own: this host, or
/// `ZUIS_PUBLIC_URL`. With `required`, a request with none is refused too, as a
/// browser always sends one with a write.
pub(super) fn own_origin(headers: &HeaderMap, public: Option<&str>, required: bool) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return !required;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    if public.is_some_and(|p| p.eq_ignore_ascii_case(origin)) {
        return true;
    }
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let authority = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"));
    matches!((authority, host), (Some(a), Some(h)) if a.eq_ignore_ascii_case(h))
}

const CSRF_HEADER: &str = "x-zuis-csrf";

fn csrf_failed(message: &str) -> Failure {
    Failure::new(StatusCode::FORBIDDEN, "csrf_failed", message)
}

/// A write made with the session cookie: the CSRF value of the session in
/// `X-Zuis-CSRF`, and an `Origin` of zuisd's own (SERVER-5).
fn csrf(app: &App, headers: &HeaderMap, expected: &str) -> Result<(), Failure> {
    if !own_origin(headers, app.public_url.as_deref(), true) {
        return Err(csrf_failed(
            "a write with a session needs an Origin of zuisd's own",
        ));
    }
    let sent = headers.get(CSRF_HEADER).and_then(|v| v.to_str().ok());
    if sent.is_some_and(|s| crate::auth::crypto::same(s.as_bytes(), expected.as_bytes())) {
        Ok(())
    } else {
        Err(csrf_failed(
            "a write with a session needs its X-Zuis-CSRF value",
        ))
    }
}

pub(super) async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    match refusal(&app.hosts, &request) {
        Some(failure) => failure.into_response(),
        None => next.run(request).await,
    }
}
