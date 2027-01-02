//! The socket the bot's own `zuis` reaches (@ref RUNNER-1): plain HTTP/1 on a unix
//! socket inside the runtime. A send is taken and passed to the node; anything
//! else is refused.

use std::convert::Infallible;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::UnixListener;
use zuis_runner_proto::calls::SendReq;

use crate::link::{Outbox, SendError};

/// The most a request may weigh.
const MAX_BODY: usize = 4 * 1024 * 1024;

/// What the bot's `zuis` is told for anything but a send.
pub const REFUSED: &str = "this zuis can only send from a bot in a container";

fn reply(status: StatusCode, code: &str, message: &str, retry_safe: bool) -> Response<Full<Bytes>> {
    json_reply(
        status,
        &json!({ "error": { "code": code, "message": message, "retry_safe": retry_safe } }),
    )
}

fn json_reply(status: StatusCode, body: &Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .expect("a status and a header make a response")
}

/// The name in `/v1/bots/{name}/messages`.
fn target(path: &str) -> Option<&str> {
    let name = path.strip_prefix("/v1/bots/")?.strip_suffix("/messages")?;
    (!name.is_empty() && !name.contains('/')).then_some(name)
}

async fn handle(
    request: Request<Incoming>,
    bot: Arc<str>,
    outbox: Arc<Outbox>,
    wait: Duration,
) -> Response<Full<Bytes>> {
    let Some(to) = (request.method() == Method::POST)
        .then(|| target(request.uri().path()))
        .flatten()
        .map(str::to_owned)
    else {
        return reply(StatusCode::FORBIDDEN, "refused", REFUSED, false);
    };
    let body = match Limited::new(request.into_body(), MAX_BODY).collect().await {
        Ok(body) => body.to_bytes(),
        Err(_) => {
            return reply(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request",
                "the message is too large",
                false,
            );
        }
    };
    // The text and the mode are taken. A `from_bot` in the request is not the
    // bot's to name: the node sets it from the connection.
    let (text, mode) = match serde_json::from_slice::<Value>(&body) {
        Ok(Value::Object(object)) => match object.get("text") {
            Some(Value::String(text)) => match object.get("mode") {
                None | Some(Value::Null) => (text.clone(), None),
                Some(Value::String(mode)) => (text.clone(), Some(mode.clone())),
                Some(_) => {
                    return reply(
                        StatusCode::BAD_REQUEST,
                        "invalid_request",
                        "mode is queue, steer or now",
                        false,
                    );
                }
            },
            _ => {
                return reply(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "a message has a text",
                    false,
                );
            }
        },
        _ => {
            return reply(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "the body is not a JSON object",
                false,
            );
        }
    };
    match outbox.send(&bot, SendReq { to, text, mode }, wait).await {
        Ok(answer) => {
            let status = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::BAD_GATEWAY);
            json_reply(status, &answer.body)
        }
        Err(SendError::NotConnected) => reply(
            StatusCode::SERVICE_UNAVAILABLE,
            "engine_unavailable",
            "this bot has no connection to zuisd now; nothing was sent",
            true,
        ),
        Err(SendError::Lost) => reply(
            StatusCode::BAD_GATEWAY,
            "engine_failed",
            "the connection to zuisd broke; the message may have arrived",
            false,
        ),
        Err(SendError::Node(error)) => reply(
            StatusCode::BAD_GATEWAY,
            "engine_failed",
            &error.message,
            false,
        ),
    }
}

/// Binds the socket: a file left by an earlier run is replaced, and only the
/// user the runner runs as may use it.
pub fn bind(path: &Path) -> std::io::Result<UnixListener> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Serves the socket for as long as it runs.
pub async fn serve(listener: UnixListener, bot: String, outbox: Arc<Outbox>, wait: Duration) {
    let bot: Arc<str> = bot.into();
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let (bot, outbox) = (bot.clone(), outbox.clone());
        tokio::spawn(async move {
            let service = service_fn(move |request| {
                let (bot, outbox) = (bot.clone(), outbox.clone());
                async move { Ok::<_, Infallible>(handle(request, bot, outbox, wait).await) }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}
