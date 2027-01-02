//! `zuis` with `ZUIS_URL=unix:<path>`: in a container, it can send, as the
//! bot of the runner, and do nothing else.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Ran, zuis_env};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::net::UnixListener;
use tokio_tungstenite::tungstenite::Message;
use zuis_runner::send_socket;
use zuis_runner::{Backoff, LinkConfig, Outbox};
use zuis_runner_proto::calls::*;
use zuis_runner_proto::{Frame, Kind};

type Ws = tokio_tungstenite::WebSocketStream<tokio::net::UnixStream>;

struct Rig {
    url: String,
    ws: Ws,
    _dir: tempfile::TempDir,
}

/// A runner of the bot `bot-a`, connected to a node that this test plays.
async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let node = UnixListener::bind(dir.path().join("node.sock")).unwrap();
    let token = dir.path().join("token");
    std::fs::write(&token, "t").unwrap();
    let runner_socket = dir.path().join("runner.sock");
    let outbox = Arc::new(Outbox::default());
    let listener = send_socket::bind(&runner_socket).unwrap();
    tokio::spawn(send_socket::serve(
        listener,
        "bot-a".into(),
        outbox.clone(),
        Duration::from_secs(10),
    ));
    let dispatcher = Arc::new(zuis_runner::Dispatcher::new(
        zuis_runner::Setup {
            bot: "bot-a".into(),
            home: dir.path().join("home"),
            hook_dir: dir.path().join("hooks"),
            version: "test".into(),
        },
        Arc::new(NoEngine),
        zuis_runner::kinds(),
    ));
    let config = LinkConfig {
        socket: dir.path().join("node.sock"),
        token_file: token,
        uid: 1,
        backoff: Backoff::new(Duration::from_millis(20), Duration::from_millis(80)),
    };
    tokio::spawn(zuis_runner::link::run(config, dispatcher, outbox));
    let (stream, _) = node.accept().await.unwrap();
    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
    let hello = next(&mut ws).await;
    ws.send(Message::Text(
        hello.ok::<BotHello>(&Empty {}).to_text().into(),
    ))
    .await
    .unwrap();
    Rig {
        url: format!("unix:{}", runner_socket.display()),
        ws,
        _dir: dir,
    }
}

async fn next(ws: &mut Ws) -> Frame {
    loop {
        if let Message::Text(text) = ws.next().await.unwrap().unwrap() {
            return Frame::from_text(&text).unwrap();
        }
    }
}

struct NoEngine;

#[async_trait::async_trait]
impl zuis_core::terminal::TerminalEngine for NoEngine {
    fn kind(&self) -> zuis_core::terminal::EngineKind {
        zuis_core::terminal::EngineKind("fake")
    }
    async fn check(
        &self,
    ) -> Result<zuis_core::terminal::EngineInfo, zuis_core::terminal::EngineError> {
        Err(zuis_core::terminal::EngineError::NotFound)
    }
    async fn find(
        &self,
        _: &zuis_core::terminal::BotLabel,
    ) -> Result<Vec<zuis_core::terminal::Found>, zuis_core::terminal::EngineError> {
        Ok(vec![])
    }
    async fn start_session(
        &self,
        _: &zuis_core::terminal::SessionSpec,
    ) -> Result<zuis_core::terminal::Found, zuis_core::terminal::EngineError> {
        Err(zuis_core::terminal::EngineError::NotFound)
    }
    async fn stop_session(
        &self,
        _: &zuis_core::terminal::SessionRef,
    ) -> Result<(), zuis_core::terminal::EngineError> {
        Ok(())
    }
    async fn submit(
        &self,
        _: &zuis_core::terminal::SessionRef,
        _: &str,
    ) -> Result<(), zuis_core::terminal::EngineError> {
        Ok(())
    }
    async fn send_keys(
        &self,
        _: &zuis_core::terminal::SessionRef,
        _: &[zuis_core::Input],
    ) -> Result<(), zuis_core::terminal::EngineError> {
        Ok(())
    }
    async fn resize(
        &self,
        _: &zuis_core::terminal::SessionRef,
        _: zuis_core::PaneSize,
    ) -> Result<(), zuis_core::terminal::EngineError> {
        Ok(())
    }
    async fn peek(
        &self,
        _: &zuis_core::terminal::SessionRef,
        _: &zuis_core::ScreenRequest,
    ) -> Result<zuis_core::ScreenText, zuis_core::terminal::EngineError> {
        Err(zuis_core::terminal::EngineError::NotFound)
    }
}

fn delivered() -> SendRes {
    SendRes {
        status: 200,
        body: json!({
            "bot": "bot-b", "outcome": "delivered", "bytes": 5,
            "removed_chars": 0, "at": "2026-01-01T00:00:00Z", "detail": null
        }),
    }
}

async fn run(rig: &mut Rig, args: &[&str], env: &[(&str, &str)]) -> (Ran, Option<Frame>) {
    let (url, args, env): (String, Vec<String>, Vec<(String, String)>) = (
        rig.url.clone(),
        args.iter().map(|a| (*a).to_owned()).collect(),
        env.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    );
    let mut ran = tokio::spawn(async move {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        zuis_env(&url, &args, "", &env).await
    });
    // What the node sees, if anything, before the command ends.
    tokio::select! {
        frame = next(&mut rig.ws) => {
            let reply = if frame.kind == Kind::BotInterrupt {
                let done = SendRes { status: 204, body: serde_json::Value::Null };
                frame.ok::<BotInterrupt>(&done)
            } else {
                frame.ok::<BotSend>(&delivered())
            };
            let reply = reply.to_text();
            rig.ws.send(Message::Text(reply.into())).await.unwrap();
            (ran.await.unwrap(), Some(frame))
        }
        done = &mut ran => (done.unwrap(), None),
    }
}

#[tokio::test]
async fn a_send_over_unix_works_and_names_no_sender_and_no_credential() {
    let mut rig = rig().await;
    // The bot's own environment says who it is, and the client credentials
    // are set: none of it goes over this socket.
    let env = [
        ("ZUIS_BOT", "someone-else"),
        ("ZUIS_CLIENT_ID", "ci"),
        ("ZUIS_CLIENT_SECRET", "secret-xyz"),
    ];
    let (ran, frame) = run(&mut rig, &["send", "bot-b", "hello"], &env).await;
    let frame = frame.expect("the node got a send");
    assert_eq!((frame.kind, frame.bot.as_str()), (Kind::BotSend, "bot-a"));
    assert_eq!(frame.body, json!({"to": "bot-b", "text": "hello"}));
    assert_eq!(
        (ran.code, ran.out.trim()),
        (0, "delivered (5 bytes)"),
        "{}",
        ran.err
    );
    // --json prints the answer as it is.
    let (ran, _) = run(&mut rig, &["--json", "send", "bot-b", "hello"], &[]).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    let said: serde_json::Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(said["outcome"], "delivered");
}

// @proves send-socket.cli-refuses
#[tokio::test]
async fn every_other_command_is_refused_and_nothing_reaches_the_node() {
    let mut rig = rig().await;
    for args in [
        &["ls"][..],
        &["start", "bot-b"],
        &["stop", "bot-b"],
        &["rm", "bot-b"],
        &["peek", "bot-b"],
        &["keys", "bot-b", "Enter"],
        &["logs"],
        &["queue", "bot-b"],
        &["profiles"],
        &["client", "ls"],
        &["auth", "status"],
        &["create", "x", "--profile", "p"],
    ] {
        let (ran, frame) = run(&mut rig, args, &[]).await;
        assert!(frame.is_none(), "{args:?}");
        assert_eq!(ran.code, 1, "{args:?}");
        assert!(
            ran.err
                .contains("this zuis can only send and interrupt from a bot in a container"),
            "{args:?}: {}",
            ran.err
        );
        assert_eq!(ran.out, "", "{args:?}");
    }
}

#[tokio::test]
async fn a_bad_name_and_a_bad_address_are_caught_here() {
    let mut rig = rig().await;
    for name in ["../x", "a/b", "a b", ".."] {
        let (ran, frame) = run(&mut rig, &["send", name, "x"], &[]).await;
        assert!(frame.is_none(), "{name}");
        assert_eq!(ran.code, 2, "{name}: {}", ran.err);
    }
    let missing = zuis_env(
        "unix:/nonexistent/runner.sock",
        &["send", "bot-b", "x"],
        "",
        &[],
    )
    .await;
    assert_eq!(missing.code, 3, "{}", missing.err);
    let empty = zuis_env("unix:", &["send", "bot-b", "x"], "", &[]).await;
    assert_eq!(empty.code, 2, "{}", empty.err);
}

#[tokio::test]
async fn an_error_of_the_node_is_shown_with_its_code() {
    let mut rig = rig().await;
    let url = rig.url.clone();
    let ran = tokio::spawn(async move { zuis_env(&url, &["send", "gone", "x"], "", &[]).await });
    let frame = next(&mut rig.ws).await;
    let body =
        json!({"error": {"code": "bot_not_found", "message": "no bot gone", "retry_safe": false}});
    rig.ws
        .send(Message::Text(
            frame
                .ok::<BotSend>(&SendRes { status: 404, body })
                .to_text()
                .into(),
        ))
        .await
        .unwrap();
    let ran = ran.await.unwrap();
    assert_eq!(ran.code, 1);
    assert!(
        ran.err.contains("bot not found") || ran.err.contains("bot_not_found"),
        "{}",
        ran.err
    );
}

/// The request as the CLI writes it, read off a socket with nothing between:
/// the text and nothing else, and no credential, whatever the environment says.
#[tokio::test]
async fn the_request_carries_the_text_only_and_no_credential() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let url = format!("unix:{}", path.display());
    let env = [
        ("ZUIS_BOT", "someone-else"),
        ("ZUIS_CLIENT_ID", "ci"),
        ("ZUIS_CLIENT_SECRET", "secret-xyz"),
        ("ZUIS_TOKEN", "tok-abc"),
    ];
    let ran = tokio::spawn({
        let url = url.clone();
        async move { zuis_env(&url, &["send", "bot-b", "hello there"], "", &env).await }
    });
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut raw = Vec::new();
    let mut buf = [0_u8; 4096];
    let (head, body) = loop {
        let n = stream.read(&mut buf).await.unwrap();
        raw.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&raw).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let wanted: usize = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse().unwrap())
                })
                .unwrap();
            if body.len() >= wanted {
                break (head.to_owned(), body.to_owned());
            }
        }
    };
    let answer = delivered().body.to_string();
    stream
        .write_all(
            format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len())
                .as_bytes(),
        )
        .await
        .unwrap();
    let ran = ran.await.unwrap();
    assert_eq!(ran.code, 0, "{}", ran.err);
    let lower = head.to_ascii_lowercase();
    assert!(
        lower.starts_with("post /v1/bots/bot-b/messages http/1.1"),
        "{head}"
    );
    assert!(!lower.contains("authorization"), "{head}");
    assert!(
        !head.contains("secret-xyz") && !head.contains("tok-abc") && !head.contains("someone-else"),
        "{head}"
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap(),
        json!({"text": "hello there"})
    );
}

#[tokio::test]
async fn a_mode_goes_with_the_text() {
    let mut rig = rig().await;
    for mode in ["queue", "steer", "now"] {
        let flag = format!("--{mode}");
        let (ran, frame) = run(&mut rig, &["send", "bot-b", "hi", &flag], &[]).await;
        let frame = frame.expect("the node got a send");
        assert_eq!(
            frame.body,
            json!({"to": "bot-b", "text": "hi", "mode": mode})
        );
        assert_eq!(ran.code, 0, "{}", ran.err);
    }
}

#[tokio::test]
async fn an_interrupt_over_unix_names_only_its_target() {
    let mut rig = rig().await;
    let env = [("ZUIS_BOT", "someone-else")];
    let (ran, frame) = run(&mut rig, &["interrupt", "bot-b"], &env).await;
    let frame = frame.expect("the node got an interrupt");
    assert_eq!(
        (frame.kind, frame.bot.as_str()),
        (Kind::BotInterrupt, "bot-a")
    );
    assert_eq!(frame.body, json!({"to": "bot-b"}));
    assert_eq!((ran.code, ran.out.as_str()), (0, ""), "{}", ran.err);
}
