//! The client against answers with values and fields it does not know.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;

use zuis_api::{BotStatus, Client, ClientError, SendOutcome, StatusReason};

/// Answers one request with `body` and returns the request's first line and
/// headers.
fn answer_once(status: &str, body: &str) -> (Client, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    let reply = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let mut head = String::new();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("line");
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().expect("length");
            }
            if line == "\r\n" {
                break;
            }
            head.push_str(&line);
        }
        reader.read_exact(&mut vec![0; length]).expect("body");
        stream.write_all(reply.as_bytes()).expect("reply");
        head
    });
    let client = Client::new(&format!("http://{address}")).expect("client");
    (client, server)
}

#[tokio::test]
async fn t17_values_from_a_newer_server_do_not_fail() {
    let bot = r#"{"items":[{"name":"a","profile":"p","home":"/srv/a","epoch":1,
        "provider":"sdk","kind":"later","agent":{"url":"x"},"status":"sleeping","reason":"dreaming","created_at":"2026-01-01T00:00:00Z","last_active_at":null,"machine":"m",
        "new_field":true}],"next":null}"#;
    let (client, _server) = answer_once("200 OK", bot);
    let list = client.bots(None, None, None).await.expect("list");
    assert_eq!(list.items[0].status, BotStatus::Other("sleeping".into()));
    assert_eq!(list.items[0].status.as_str(), "sleeping");
    assert_eq!(list.items[0].reason, StatusReason::Other("dreaming".into()));
    assert_eq!(list.items[0].status.rank(), BotStatus::Unknown.rank());
    assert_eq!(
        (list.items[0].provider.as_str(), list.items[0].kind.as_str()),
        ("sdk", "later")
    );

    let sent = r#"{"bot":"a","outcome":"queued","bytes":2,"removed_chars":0,
        "at":"2026-01-01T00:00:00Z","detail":null}"#;
    let (client, _server) = answer_once("200 OK", sent);
    let result = client.send("a", "hi").await.expect("send");
    assert_eq!(result.outcome, SendOutcome::Other("queued".into()));

    let error = r#"{"error":{"code":"new_code","message":"m","retry_safe":false}}"#;
    let (client, _server) = answer_once("418 I'm a teapot", error);
    let failed = client.bot("a").await.expect_err("refused");
    assert!(
        matches!(&failed, ClientError::Api { status: 418, error, .. } if error.code == "new_code"),
        "{failed:?}"
    );
}

#[tokio::test]
async fn t17_a_post_is_json_and_a_name_stays_one_segment() {
    let (client, server) = answer_once("200 OK", "{}");
    let _ = client.stop("a/../b").await;
    let head = server.join().expect("server");
    assert!(
        head.starts_with("POST /v1/bots/a%2F..%2Fb/stop HTTP/1.1"),
        "{head}"
    );
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: application/json"),
        "{head}"
    );

    let nobody = Client::new("http://127.0.0.1:1").expect("client");
    let failed = nobody.health().await.expect_err("no server");
    assert!(matches!(failed, ClientError::Unreachable(_)), "{failed:?}");
}

#[tokio::test]
async fn a_dot_name_reaches_no_route() {
    // Nobody listens: a request that left would be `Unreachable`.
    let client = Client::new("http://127.0.0.1:1").expect("client");
    for name in [".", ".."] {
        for failed in [
            client.bot(name).await.map(drop),
            client.stop(name).await.map(drop),
            client.remove(name, true).await,
        ] {
            assert!(matches!(failed, Err(ClientError::Name(_))), "{failed:?}");
        }
    }
}
