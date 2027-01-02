mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Conn, Node, place};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use zuis_runner::send_socket::{self, REFUSED};
use zuis_runner::{Backoff, LinkConfig, Outbox};
use zuis_runner_proto::Kind;
use zuis_runner_proto::calls::*;

/// One HTTP/1 request and what comes back: the status and the body.
async fn http(
    socket: &std::path::Path,
    method: &str,
    path: &str,
    extra: &str,
    body: &str,
) -> (u16, Value) {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nhost: runner\r\nconnection: close\r\ncontent-type: application/json\r\n{extra}content-length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut raw))
        .await
        .unwrap()
        .unwrap();
    let raw = String::from_utf8(raw).unwrap();
    let status = raw.split(' ').nth(1).unwrap().parse().unwrap();
    let body = raw.split("\r\n\r\n").nth(1).unwrap_or_default();
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

struct Rig {
    socket: std::path::PathBuf,
    conn: Option<Conn>,
    _run: Option<tokio::task::JoinHandle<()>>,
    _p: common::Place,
}

async fn rig(connected: bool) -> Rig {
    let p = place();
    let socket = p.dir.path().join("runner.sock");
    let outbox = Arc::new(Outbox::default());
    let listener = send_socket::bind(&socket).unwrap();
    tokio::spawn(send_socket::serve(
        listener,
        "bot-a".into(),
        outbox.clone(),
        Duration::from_secs(5),
    ));
    let (mut conn, mut run) = (None, None);
    if connected {
        let node = Node::at(p.dir.path().join("node.sock"));
        let token = p.dir.path().join("token");
        std::fs::write(&token, "t").unwrap();
        let config = LinkConfig {
            socket: node.path.clone(),
            token_file: token,
            uid: 1,
            backoff: Backoff::new(Duration::from_millis(20), Duration::from_millis(80)),
        };
        run = Some(tokio::spawn(zuis_runner::link::run(
            config,
            p.dispatcher.clone(),
            outbox,
        )));
        let mut c = node.accept().await;
        c.welcome().await;
        conn = Some(c);
    }
    Rig {
        socket,
        conn,
        _run: run,
        _p: p,
    }
}

// @proves send-socket.sender-from-connection
#[tokio::test]
async fn a_send_over_the_socket_reaches_the_node_as_the_bots_own() {
    let mut rig = rig(true).await;
    let socket = rig.socket.clone();
    let client = tokio::spawn(async move {
        http(
            &socket,
            "POST",
            "/v1/bots/bot-b/messages",
            "authorization: Bearer from-the-bot\r\n",
            &json!({"text": "hello b", "from_bot": "somebody-else"}).to_string(),
        )
        .await
    });
    let conn = rig.conn.as_mut().unwrap();
    let frame = conn.next().await;
    assert_eq!((frame.kind, frame.bot.as_str()), (Kind::BotSend, "bot-a"));
    // The body names the target and the text, and no sender and no credential.
    assert_eq!(frame.body, json!({"to": "bot-b", "text": "hello b"}));
    conn.send(&frame.ok::<BotSend>(&SendRes {
        status: 200,
        body: json!({"delivery": "delivered"}),
    }))
    .await;
    assert_eq!(
        client.await.unwrap(),
        (200, json!({"delivery": "delivered"}))
    );
    // An error of the node's, with its status.
    let socket = rig.socket.clone();
    let client = tokio::spawn(async move {
        http(
            &socket,
            "POST",
            "/v1/bots/gone/messages",
            "",
            r#"{"text":"x","mode":"now"}"#,
        )
        .await
    });
    let conn = rig.conn.as_mut().unwrap();
    let frame = conn.next().await;
    assert_eq!(frame.body["mode"], "now", "the mode goes with the text");
    let body = json!({"error": {"code": "bot_not_found", "message": "no", "retry_safe": false}});
    conn.send(&frame.ok::<BotSend>(&SendRes {
        status: 404,
        body: body.clone(),
    }))
    .await;
    assert_eq!(client.await.unwrap(), (404, body));
}

// @proves send-socket.only-these-requests
#[tokio::test]
async fn anything_but_a_send_and_an_interrupt_is_refused() {
    let rig = rig(true).await;
    let cases = [
        ("GET", "/v1/bots/bot-b/messages"),
        ("DELETE", "/v1/bots/bot-b/messages"),
        ("PUT", "/v1/bots/bot-b/messages"),
        ("POST", "/v1/bots"),
        ("GET", "/v1/bots"),
        ("POST", "/v1/bots/bot-b/start"),
        ("POST", "/v1/bots/bot-b/stop"),
        ("POST", "/v1/bots/bot-b/keys"),
        ("POST", "/v1/bots/bot-b/ready"),
        ("DELETE", "/v1/bots/bot-b"),
        ("GET", "/v1/bots/bot-b/queue"),
        ("DELETE", "/v1/bots/bot-b/queue"),
        ("PATCH", "/v1/bots/bot-b/queue/1"),
        ("GET", "/v1/bots/bot-b/interrupt"),
        ("DELETE", "/v1/bots/bot-b/interrupt"),
        ("POST", "/v1/bots//interrupt"),
        ("POST", "/v1/bots/a/b/interrupt"),
        ("POST", "/v1/bots/bot-b/interrupt/extra"),
        ("POST", "/v1/bots/bot-binterrupt"),
        ("POST", "/v1/bots/bot-b/messages/extra"),
        ("POST", "/v1/bots//messages"),
        ("POST", "/v1/bots/a/b/messages"),
        ("GET", "/v1/logs"),
        ("GET", "/v1/profiles"),
        ("POST", "/v1/profiles"),
        ("PUT", "/v1/profiles/claude"),
        ("GET", "/v1/settings"),
        ("PUT", "/v1/settings"),
        ("POST", "/v1/runner"),
        ("GET", "/"),
    ];
    for (method, path) in cases {
        let (status, body) = http(&rig.socket, method, path, "", r#"{"text":"x"}"#).await;
        assert_eq!(status, 403, "{method} {path}");
        assert_eq!(body["error"]["code"], "refused", "{method} {path}");
        assert_eq!(body["error"]["message"], REFUSED, "{method} {path}");
    }
}

#[tokio::test]
async fn a_bad_body_is_invalid_request_and_nothing_is_sent() {
    let mut rig = rig(true).await;
    for body in [
        "",
        "not json",
        "[]",
        r#"{"nope":1}"#,
        r#"{"text":5}"#,
        r#"{"text":"x","mode":5}"#,
    ] {
        let (status, answer) = http(&rig.socket, "POST", "/v1/bots/bot-b/messages", "", body).await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(answer["error"]["code"], "invalid_request");
    }
    // Nothing reached the node: the next thing it sees is the next real send.
    let socket = rig.socket.clone();
    let client = tokio::spawn(async move {
        http(
            &socket,
            "POST",
            "/v1/bots/bot-b/messages",
            "",
            r#"{"text":"ok"}"#,
        )
        .await
    });
    let conn = rig.conn.as_mut().unwrap();
    let frame = conn.next().await;
    assert_eq!(frame.body, json!({"to": "bot-b", "text": "ok"}));
    conn.send(&frame.ok::<BotSend>(&SendRes {
        status: 200,
        body: json!({}),
    }))
    .await;
    assert_eq!(client.await.unwrap().0, 200);
}

#[tokio::test]
async fn without_a_connection_the_send_is_refused_before_it_is_sent() {
    let rig = rig(false).await;
    let (status, body) = http(
        &rig.socket,
        "POST",
        "/v1/bots/bot-b/messages",
        "",
        r#"{"text":"x"}"#,
    )
    .await;
    assert_eq!(status, 503);
    assert_eq!(body["error"]["code"], "engine_unavailable");
    assert_eq!(body["error"]["retry_safe"], true);
}

// @proves send-socket.owner-only
#[tokio::test]
async fn the_socket_is_for_the_runners_user_only_and_a_stale_file_is_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run").join("runner.sock");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "left by an earlier run").unwrap();
    let _listener = send_socket::bind(&path).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

// Who asks is the connection's to say, for an interrupt too.
// @proves send-socket.sender-from-connection
#[tokio::test]
async fn an_interrupt_over_the_socket_is_asked_by_the_bot_of_the_connection() {
    let mut rig = rig(true).await;
    let socket = rig.socket.clone();
    let client = tokio::spawn(async move {
        http(
            &socket,
            "POST",
            "/v1/bots/bot-b/interrupt",
            "",
            &json!({"from_bot": "somebody-else"}).to_string(),
        )
        .await
    });
    let conn = rig.conn.as_mut().unwrap();
    let frame = conn.next().await;
    assert_eq!(
        (frame.kind, frame.bot.as_str()),
        (Kind::BotInterrupt, "bot-a")
    );
    assert_eq!(frame.body, json!({"to": "bot-b"}));
    conn.send(&frame.ok::<BotInterrupt>(&SendRes {
        status: 204,
        body: Value::Null,
    }))
    .await;
    assert_eq!(client.await.unwrap(), (204, Value::Null));
}
