//! What a request must pass before any handler sees it (SERVER-1). With no auth,
//! these keep a web page open on the same machine from driving the bots.

use std::net::IpAddr;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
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
}

impl HostRule {
    /// `remote` also accepts any IP address, for a server opened to a network.
    pub fn new(listen: IpAddr, port: u16, remote: bool) -> Self {
        Self {
            port,
            listen,
            any_address: remote,
        }
    }

    pub fn allows(&self, host: &str) -> bool {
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
    if request.method() == Method::POST && !header(header::CONTENT_TYPE).is_some_and(is_json) {
        return Some(Failure::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "POST needs content-type application/json",
        ));
    }
    None
}

pub(super) async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    match refusal(&app.hosts, &request) {
        Some(failure) => failure.into_response(),
        None => next.run(request).await,
    }
}
