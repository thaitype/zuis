//! One JSON line per request and per answer, on a new connection each time.
//! Herdr promises no compatibility, so unknown fields are ignored (@ref HERDR-1).

use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::time::timeout;
use zuis_core::terminal::EngineError;

/// Far more than 1000 screen lines need.
const MAX_REPLY: u64 = 16 * 1024 * 1024;

async fn exchange(stream: UnixStream, request: &[u8]) -> Result<String, EngineError> {
    let mut stream = BufReader::new(stream);
    // From here on the request may have arrived, so a failure is `Lost`.
    stream
        .write_all(request)
        .await
        .map_err(|_| EngineError::Lost)?;
    let mut reply = String::new();
    (&mut stream)
        .take(MAX_REPLY)
        .read_line(&mut reply)
        .await
        .map_err(|_| EngineError::Lost)?;
    if !reply.ends_with('\n') {
        return Err(EngineError::Lost);
    }
    Ok(reply)
}

pub(crate) async fn call(
    socket: &Path,
    limit: Duration,
    method: &str,
    params: Value,
) -> Result<Value, EngineError> {
    let unavailable = |reason: String| EngineError::Unavailable(reason);
    let stream = timeout(limit, UnixStream::connect(socket))
        .await
        .map_err(|_| unavailable("connecting took too long".into()))?
        .map_err(|e| match e.kind() {
            // No socket, or one that nothing listens on any more.
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
                EngineError::NoServer(e.to_string())
            }
            _ => unavailable(e.to_string()),
        })?;
    let mut request = json!({ "id": "1", "method": method, "params": params }).to_string();
    request.push('\n');
    let reply = timeout(limit, exchange(stream, request.as_bytes()))
        .await
        .map_err(|_| EngineError::Timeout)??;
    let mut reply: Value = serde_json::from_str(&reply).map_err(|_| EngineError::Lost)?;
    if let Some(error) = reply.get("error") {
        let text = |key: &str| {
            error
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        return Err(match text("code").as_str() {
            "pane_not_found" => EngineError::NotFound,
            code => EngineError::Rejected {
                code: code.to_owned(),
                message: text("message"),
            },
        });
    }
    reply
        .get_mut("result")
        .map(Value::take)
        .ok_or(EngineError::Lost)
}

pub(crate) fn read<T: DeserializeOwned>(result: Value) -> Result<T, EngineError> {
    serde_json::from_value(result).map_err(|e| EngineError::Rejected {
        code: "unexpected_reply".into(),
        message: e.to_string(),
    })
}
