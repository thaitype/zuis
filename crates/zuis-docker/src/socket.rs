//! One HTTP request to the Docker Engine over a unix socket (`DOCKER_HOST`, else
//! `/var/run/docker.sock`). No other crate speaks to Docker.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http::{Method, Request, Uri};
use http_body_util::{BodyExt, Full};
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde::Serialize;
use tokio::net::UnixStream;

const DEFAULT_SOCKET: &str = "/var/run/docker.sock";
/// The answer of Docker is never larger than this; a bigger one is an error, not memory.
const MAX_ANSWER: usize = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum DockerError {
    /// Docker did not answer: no socket, refused, closed, or too slow.
    #[error("Docker does not answer: {0}")]
    Unreachable(String),
    /// Docker answered with a status that the caller did not expect.
    #[error("Docker answered {status}: {message}")]
    Status { status: u16, message: String },
    /// Docker answered, but not with what the API says.
    #[error("Docker gave an answer that cannot be read: {0}")]
    Malformed(String),
}

impl DockerError {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Status { status, .. } => Some(*status),
            _ => None,
        }
    }
}

/// The socket of `DOCKER_HOST`: `unix:///path` or a plain path. Anything else (such as
/// `tcp://`) is not supported in 0.7, and the reason is returned for `GET /v1/runtimes`.
pub fn parse_host(host: Option<&str>) -> Result<PathBuf, String> {
    match host.map(str::trim).filter(|h| !h.is_empty()) {
        None => Ok(PathBuf::from(DEFAULT_SOCKET)),
        Some(h) => {
            if let Some(path) = h.strip_prefix("unix://") {
                if path.starts_with('/') {
                    return Ok(PathBuf::from(path));
                }
                return Err(format!("DOCKER_HOST {h} is not an absolute socket path"));
            }
            if h.starts_with('/') {
                return Ok(PathBuf::from(h));
            }
            Err(format!(
                "DOCKER_HOST {h} is not a unix socket; only a unix socket is supported in 0.7"
            ))
        }
    }
}

#[derive(Clone)]
struct UnixConnector(PathBuf);

impl tower_service::Service<Uri> for UnixConnector {
    type Response = TokioIo<UnixStream>;
    type Error = std::io::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: Uri) -> Self::Future {
        let path = self.0.clone();
        Box::pin(async move { Ok(TokioIo::new(UnixStream::connect(path).await?)) })
    }
}

pub struct Reply {
    pub status: u16,
    pub body: Bytes,
}

#[derive(Clone)]
pub struct Engine {
    client: Client<UnixConnector, Full<Bytes>>,
    socket: PathBuf,
    timeout: Duration,
    /// `Some("v1.47")` once negotiated; paths then carry it.
    version: Option<String>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("socket", &self.socket)
            .field("version", &self.version)
            .finish()
    }
}

impl Engine {
    pub fn new(socket: &Path, timeout: Duration) -> Self {
        let client = Client::builder(TokioExecutor::new())
            .pool_max_idle_per_host(0)
            .build(UnixConnector(socket.to_owned()));
        Self {
            client,
            socket: socket.to_owned(),
            timeout,
            version: None,
        }
    }

    /// The same engine with another time to wait for one answer: a stop is answered after
    /// the seconds it gives the program to end.
    pub fn with_timeout(&self, timeout: Duration) -> Self {
        Self {
            timeout,
            ..self.clone()
        }
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// The API version that later calls name, such as `1.47`.
    pub fn with_api_version(mut self, version: &str) -> Self {
        self.version = Some(format!("v{version}"));
        self
    }

    /// One request. `path` starts with `/` and has no version; `query` is encoded here.
    /// A non-2xx answer is returned as it is: the caller knows which codes it expects.
    pub async fn call<B: Serialize>(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&B>,
    ) -> Result<Reply, DockerError> {
        let mut target = match (&self.version, path) {
            (Some(v), p) if p != "/version" => format!("/{v}{p}"),
            _ => path.to_owned(),
        };
        if !query.is_empty() {
            let pairs: Vec<String> = query
                .iter()
                .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
                .collect();
            target = format!("{target}?{}", pairs.join("&"));
        }
        let uri: Uri = format!("http://docker{target}")
            .parse()
            .map_err(|e| DockerError::Malformed(format!("bad request path: {e}")))?;
        let payload = match body {
            Some(b) => Bytes::from(
                serde_json::to_vec(b).map_err(|e| DockerError::Malformed(e.to_string()))?,
            ),
            None => Bytes::new(),
        };
        let mut req = Request::builder().method(method).uri(uri);
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let req = req
            .body(Full::new(payload))
            .map_err(|e| DockerError::Malformed(e.to_string()))?;
        let work = async {
            let resp = self
                .client
                .request(req)
                .await
                .map_err(|e| DockerError::Unreachable(e.to_string()))?;
            let status = resp.status().as_u16();
            let body = http_body_util::Limited::new(resp.into_body(), MAX_ANSWER)
                .collect()
                .await
                .map_err(|e| DockerError::Unreachable(e.to_string()))?
                .to_bytes();
            Ok(Reply { status, body })
        };
        match tokio::time::timeout(self.timeout, work).await {
            Ok(r) => r,
            Err(_) => Err(DockerError::Unreachable(format!(
                "no answer in {} s",
                self.timeout.as_secs_f32()
            ))),
        }
    }
}

/// Percent-encodes a query part.
pub(crate) fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
