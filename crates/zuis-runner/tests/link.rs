mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Node, place, text};
use zuis_runner::{Backoff, LinkConfig, Outbox, SendError};
use zuis_runner_proto::calls::*;
use zuis_runner_proto::{Frame, Kind, PROTOCOL_VERSION};

fn config(node: &Node, token: &std::path::Path) -> LinkConfig {
    LinkConfig {
        socket: node.path.clone(),
        token_file: token.to_owned(),
        uid: 4242,
        backoff: Backoff::new(Duration::from_millis(20), Duration::from_millis(80)),
    }
}

#[test]
fn the_backoff_starts_at_a_second_doubles_to_thirty_and_starts_again() {
    let mut backoff = Backoff::standard();
    let waits: Vec<u64> = (0..8).map(|_| backoff.wait().as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
    backoff.reset();
    assert_eq!(backoff.wait(), Duration::from_secs(1));
}

#[tokio::test]
async fn it_connects_with_its_token_says_hello_and_answers_requests() {
    let p = place();
    let node = Node::at(p.dir.path().join("node.sock"));
    let token = p.dir.path().join("token");
    std::fs::write(&token, "secret-token\n").unwrap();
    let outbox = Arc::new(Outbox::default());
    let run = tokio::spawn(zuis_runner::link::run(
        config(&node, &token),
        p.dispatcher.clone(),
        outbox,
    ));
    let mut conn = node.accept().await;
    assert_eq!(conn.auth.as_deref(), Some("Bearer secret-token"));
    assert_eq!(conn.route, "/v1/runner");
    let hello = conn.welcome().await;
    assert_eq!(hello.bot, "bot-a");
    let body: HelloReq = hello.request_body().unwrap();
    assert_eq!(
        body,
        HelloReq {
            protocol: PROTOCOL_VERSION,
            runner_version: "0.0.0-test".into(),
            bot: "bot-a".into(),
            uid: 4242,
            resume_from: 1,
        }
    );
    // The node asks, and the answer carries the id of the request.
    let ask = Frame::request::<TermFind>("bot-a", 77, &FindReq { label: "l".into() });
    conn.send(&ask).await;
    let answer = conn.next().await;
    assert_eq!((answer.id, answer.kind), (Some(77), Kind::TermFind));
    assert_eq!(
        answer.answer::<TermFind>().unwrap().unwrap().found[0].session,
        "p1"
    );
    // Many at once, each answered under its own id.
    for id in 100..110 {
        conn.send(&Frame::request::<TermCheck>("bot-a", id, &Empty {}))
            .await;
    }
    let mut ids: Vec<u64> = Vec::new();
    for _ in 100..110 {
        ids.push(conn.next().await.id.unwrap());
    }
    ids.sort_unstable();
    assert_eq!(ids, (100..110).collect::<Vec<_>>());
    run.abort();
}

#[tokio::test]
async fn after_a_break_it_connects_again_with_the_token_it_finds_then() {
    let p = place();
    let node = Node::at(p.dir.path().join("node.sock"));
    let token = p.dir.path().join("token");
    std::fs::write(&token, "first").unwrap();
    let outbox = Arc::new(Outbox::default());
    let run = tokio::spawn(zuis_runner::link::run(
        config(&node, &token),
        p.dispatcher.clone(),
        outbox.clone(),
    ));
    let mut conn = node.accept().await;
    assert_eq!(conn.auth.as_deref(), Some("Bearer first"));
    conn.welcome().await;
    std::fs::write(&token, "second").unwrap();
    drop(conn);
    let mut again = node.accept().await;
    assert_eq!(again.auth.as_deref(), Some("Bearer second"));
    again.welcome().await;
    // A node that goes away for a while: the runner keeps trying.
    drop(again);
    tokio::time::sleep(Duration::from_millis(150)).await;
    let mut third = node.accept().await;
    third.welcome().await;
    run.abort();
}

#[tokio::test]
async fn a_node_that_refuses_the_hello_is_tried_again_later() {
    let p = place();
    let node = Node::at(p.dir.path().join("node.sock"));
    let token = p.dir.path().join("token");
    std::fs::write(&token, "t").unwrap();
    let run = tokio::spawn(zuis_runner::link::run(
        config(&node, &token),
        p.dispatcher.clone(),
        Arc::default(),
    ));
    let mut conn = node.accept().await;
    let hello = conn.next().await;
    conn.send(&hello.fail(&zuis_runner_proto::ErrorBody::new(
        zuis_runner_proto::Code::UnsupportedVersion,
        "wanted 0.7.0",
    )))
    .await;
    let mut again = node.accept().await;
    again.welcome().await;
    run.abort();
}

#[tokio::test]
async fn no_token_file_is_no_connection_and_the_runner_keeps_trying() {
    let p = place();
    let node = Node::at(p.dir.path().join("node.sock"));
    let token = p.dir.path().join("token");
    let run = tokio::spawn(zuis_runner::link::run(
        config(&node, &token),
        p.dispatcher.clone(),
        Arc::default(),
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;
    std::fs::write(&token, "late").unwrap();
    let conn = node.accept().await;
    assert_eq!(conn.auth.as_deref(), Some("Bearer late"));
    run.abort();
}

#[tokio::test]
async fn a_send_of_the_bot_goes_to_the_node_and_its_answer_comes_back() {
    let p = place();
    let node = Node::at(p.dir.path().join("node.sock"));
    let token = p.dir.path().join("token");
    std::fs::write(&token, "t").unwrap();
    let outbox = Arc::new(Outbox::default());
    // Not connected yet: nothing is sent.
    let request = SendReq {
        to: "bot-b".into(),
        text: "hi".into(),
        mode: None,
    };
    assert_eq!(
        outbox
            .send("bot-a", request.clone(), Duration::from_secs(1))
            .await,
        Err(SendError::NotConnected)
    );
    let run = tokio::spawn(zuis_runner::link::run(
        config(&node, &token),
        p.dispatcher.clone(),
        outbox.clone(),
    ));
    let mut conn = node.accept().await;
    conn.welcome().await;
    let asking = tokio::spawn({
        let (outbox, request) = (outbox.clone(), request.clone());
        async move { outbox.send("bot-a", request, Duration::from_secs(5)).await }
    });
    let sent = conn.next().await;
    assert_eq!((sent.kind, sent.bot.as_str()), (Kind::BotSend, "bot-a"));
    assert_eq!(sent.request_body::<SendReq>().unwrap(), request);
    let answer = SendRes {
        status: 200,
        body: serde_json::json!({"delivery": "delivered"}),
    };
    conn.send(&sent.ok::<BotSend>(&answer)).await;
    assert_eq!(asking.await.unwrap(), Ok(answer));
    // No answer in time: the node may have taken it.
    let late = tokio::spawn({
        let outbox = outbox.clone();
        async move {
            outbox
                .send("bot-a", request, Duration::from_millis(100))
                .await
        }
    });
    let _ = conn.next().await;
    assert_eq!(late.await.unwrap(), Err(SendError::Lost));
    // A broken connection while one waits is the same.
    let waiting = tokio::spawn({
        let outbox = outbox.clone();
        async move {
            outbox
                .send(
                    "bot-a",
                    SendReq {
                        to: "b".into(),
                        text: "x".into(),
                        mode: None,
                    },
                    Duration::from_secs(30),
                )
                .await
        }
    });
    let _ = conn.next().await;
    drop(conn);
    assert_eq!(waiting.await.unwrap(), Err(SendError::Lost));
    run.abort();
    let _ = text(&p.home);
}
