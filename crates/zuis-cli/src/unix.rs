//! `ZUIS_URL=unix:<path>`: the address of the runner of a bot in a container
//! (@ref RUNNER-1). There the `zuis` of the bot can send, and nothing else: the
//! runner takes `POST /v1/bots/{name}/messages` and refuses the rest. No
//! credential is sent and none is needed; the node says who the sender is.

use std::path::Path;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use serde_json::json;
use tokio::net::UnixStream;
use zuis_api::{ApiError, Call, Client, ClientError, ErrorEnvelope, SendResult};

use crate::Action;
use crate::output::{print, warn};
use crate::run::{Failure, REFUSED, message, report, say_sent};

/// What a person is told for any command but a send.
const ONLY_SEND: &str = "this zuis can only send from a bot in a container";

/// One request over the socket: the status and the body.
async fn request(socket: &Path, path: &str, body: String) -> Result<(u16, String), ClientError> {
    let stream = UnixStream::connect(socket)
        .await
        .map_err(|e| ClientError::Unreachable(format!("{}: {e}", socket.display())))?;
    let lost = |e: &dyn std::fmt::Display| ClientError::Lost(e.to_string());
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|e| lost(&e))?;
    tokio::spawn(connection);
    let request = Request::post(path)
        .header("host", "runner")
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body)))
        .map_err(|e| lost(&e))?;
    let answer = sender.send_request(request).await.map_err(|e| lost(&e))?;
    let status = answer.status().as_u16();
    let body = answer
        .into_body()
        .collect()
        .await
        .map_err(|e| lost(&e))?
        .to_bytes();
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

async fn send(socket: &Path, name: &str, text: &str, json: bool) -> Result<u8, ClientError> {
    Client::check_name(name)?;
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(ClientError::Name(name.to_owned()));
    }
    // Only the text goes: the node sets who the message is from.
    let body = json!({ "text": text }).to_string();
    let (status, answer) = request(socket, &format!("/v1/bots/{name}/messages"), body).await?;
    if !(200..300).contains(&status) {
        let error = serde_json::from_str::<ErrorEnvelope>(&answer).map_or_else(
            |_| ApiError {
                code: "engine_failed".into(),
                message: format!("the answer ({status}) was not understood"),
                retry_safe: false,
                detail: None,
            },
            |envelope| envelope.error,
        );
        return Err(ClientError::Api {
            status,
            error,
            body: answer,
        });
    }
    let sent = Call::<SendResult>::parse(&answer)?;
    if json {
        print(&answer);
    }
    Ok(say_sent(name, &sent, json))
}

pub async fn run(url: &str, json: bool, command: Action) -> u8 {
    let path = url.strip_prefix("unix:").unwrap_or_default();
    if path.is_empty() {
        return report(
            ClientError::Url("unix: needs a path".into()).into(),
            url,
            json,
            "",
            false,
            None,
        );
    }
    let Action::Send { name, text, how } = command else {
        warn(&format!("error: refused: {ONLY_SEND}"));
        return REFUSED;
    };
    // Not dropped without a word: the sender would think it was followed.
    if how.mode().is_some() {
        warn("error: refused: from a bot in a container a send takes no mode");
        return REFUSED;
    }
    let text = match message(text) {
        Ok(text) => text,
        Err(failure) => return report(failure, url, json, &name, false, None),
    };
    match send(Path::new(path), &name, &text, json).await {
        Ok(code) => code,
        Err(error @ ClientError::Name(_)) => report(
            Failure::Usage(error.to_string()),
            url,
            json,
            &name,
            false,
            None,
        ),
        Err(error) => report(error.into(), url, json, &name, true, None),
    }
}
