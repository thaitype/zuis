//! The `zuis` binary against the real router with a fake engine, and against a
//! stub for what a real server does not do on demand.

#[path = "../../zuis-core/tests/support/mod.rs"]
mod support;

mod common;

use std::sync::{Arc, Mutex};

use common::{Ran, zuis};
use serde_json::{Value, json};
use support::{FakeEngine, agent, stale_idle};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zuis_claude::ClaudeCode;
use zuis_core::Core;
use zuis_core::terminal::{
    EngineError, EngineKind, KindTable, StateHint, TerminalAgent, builtin_profiles,
};
use zuis_server::auth::Auth;
use zuis_server::home::HomeDirs;
use zuis_server::http::{App, HostRule, router};
use zuis_server::registry::{ProfileBase, SqliteRegistry};

struct Server {
    dir: tempfile::TempDir,
    engine: Arc<FakeEngine>,
    url: String,
}

async fn serve() -> Server {
    let dir = tempfile::tempdir().expect("dir");
    let engine = Arc::new(FakeEngine::default());
    let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new(dir.path().join("logs")))]);
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let base_profiles = ProfileBase {
        fixed: profiles,
        kinds: kinds.clone(),
        user_home: dir.path().to_owned(),
    };
    let registry = Arc::new(
        SqliteRegistry::open(
            &dir.path().join("state"),
            &[EngineKind("fake")],
            base_profiles,
        )
        .await
        .expect("state"),
    );
    let db = registry.db();
    let core = Core::new(
        registry.clone(),
        Arc::new(HomeDirs::in_dir(dir.path().join("bots"))),
        registry,
        vec![Arc::new(TerminalAgent::new(vec![engine.clone()], kinds))],
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    let hosts = HostRule::new(address.ip(), address.port(), false);
    let routes = router(Arc::new(App::new(
        core,
        vec![engine.clone()],
        hosts,
        Auth::off(db),
    )));
    tokio::spawn(async move { axum::serve(listener, routes).await });
    Server {
        dir,
        engine,
        url: format!("http://{address}"),
    }
}

impl Server {
    async fn run(&self, args: &[&str]) -> Ran {
        zuis(&self.url, args, "").await
    }

    async fn ok(&self, args: &[&str]) -> String {
        let ran = self.run(args).await;
        assert_eq!(ran.code, 0, "{args:?}: {}", ran.err);
        ran.out
    }

    async fn ready(&self, name: &str) {
        self.ok(&["create", name, "--profile", "claude"]).await;
        self.engine.play([vec![], vec![agent(StateHint::Idle)]]);
        self.ok(&["start", name]).await;
    }

    fn json(text: &str) -> Value {
        serde_json::from_str(text).expect(text)
    }
}

#[tokio::test]
async fn t14_a_bot_from_create_to_remove() {
    let s = serve().await;
    let out = s.ok(&["create", "a", "--profile", "claude"]).await;
    assert!(
        out.starts_with("created a (profile claude)\nhome: "),
        "{out}"
    );
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    assert_eq!(s.ok(&["start", "a"]).await, "a: idle (ready, epoch 1)\n");

    let table = s.ok(&["ls"]).await;
    let rows: Vec<Vec<&str>> = table
        .lines()
        .map(|l| l.split_whitespace().take(4).collect())
        .collect();
    assert_eq!(rows[0], ["NAME", "STATUS", "REASON", "PROFILE"]);
    assert_eq!(rows[1], ["a", "idle", "ready", "claude"]);

    s.engine.forget();
    assert_eq!(s.ok(&["send", "a", "hello"]).await, "delivered (5 bytes)\n");
    let piped = zuis(&s.url, &["send", "a", "-"], "two\nlines\x1b").await;
    assert_eq!(
        (piped.code, piped.out.as_str()),
        (0, "delivered (9 bytes)\n")
    );
    assert!(piped.err.contains("1 control characters were removed"));
    assert_eq!(
        s.engine.0.lock().expect("lock").submitted,
        ["hello", "two\nlines"]
    );

    assert_eq!(s.ok(&["peek", "a"]).await, "screen\n");
    // The agent is gone, so stop has nothing to wait for.
    s.engine.set(vec![stale_idle()]);
    assert_eq!(s.ok(&["stop", "a"]).await, "a: stopped (epoch 1)\n");
    s.engine.set(vec![]);
    assert_eq!(s.ok(&["rm", "a"]).await, "removed a; its home is kept\n");
    assert!(s.dir.path().join("bots/a").is_dir());

    let profiles = s.ok(&["profiles"]).await;
    assert!(
        profiles.lines().any(|l| l.starts_with("claude ")),
        "{profiles}"
    );
}

#[tokio::test]
async fn t14_keys_carry_the_epoch_the_bot_has() {
    let s = serve().await;
    s.ready("a").await;
    s.engine.set(vec![agent(StateHint::Blocked)]);
    s.engine.forget();
    assert_eq!(s.ok(&["keys", "a", "Down", "Enter"]).await, "");
    s.ok(&["keys", "a", "y", "--epoch", "1"]).await;
    assert_eq!(s.engine.writes(), ["keys", "keys"]);
    s.ok(&["keys", "a", "C-y", "M-Enter", "Delete", "F12"])
        .await;
    let old = s.run(&["keys", "a", "y", "--epoch", "7"]).await;
    assert_eq!(old.code, 1);
    assert!(old.err.starts_with("error: stale_epoch: "), "{}", old.err);
    let bad = s.run(&["keys", "a", "F13"]).await;
    assert_eq!(bad.code, 1);
    assert!(bad.err.starts_with("error: invalid_key: "), "{}", bad.err);
}

#[tokio::test]
async fn t14_a_refusal_is_exit_1_with_a_hint() {
    let s = serve().await;
    s.ok(&["create", "a", "--profile", "claude"]).await;
    let ran = s.run(&["send", "a", "hi"]).await;
    assert_eq!((ran.code, ran.out.as_str()), (1, ""));
    assert!(
        ran.err.starts_with("error: bot_not_started: "),
        "{}",
        ran.err
    );
    assert!(ran.err.contains("hint: zuis start a\n"), "{}", ran.err);

    let ran = s.run(&["--json", "send", "a", "hi"]).await;
    assert_eq!((ran.code, ran.out.as_str()), (1, ""));
    assert_eq!(Server::json(&ran.err)["error"]["code"], "bot_not_started");

    let ran = s.run(&["start", "a", "--continue"]).await;
    assert!(ran.err.contains("error: no_session: "), "{}", ran.err);

    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    s.ok(&["start", "a"]).await;
    s.engine.set(vec![stale_idle()]);
    let ran = s.run(&["send", "a", "hi"]).await;
    assert_eq!(ran.code, 1);
    assert!(
        ran.err.contains("hint: zuis start a --continue\n"),
        "{}",
        ran.err
    );
}

#[tokio::test]
async fn t14_bad_arguments_are_exit_2() {
    for args in [
        &["send", "a"][..],
        &["keys", "a"],
        &["create", "a"],
        &["peek", "a", "-n", "x"],
        &["rm", ".."],
        &["nothing"],
    ] {
        let ran = zuis("http://127.0.0.1:1", args, "").await;
        assert_eq!(ran.code, 2, "{args:?}: {}", ran.err);
    }
    let ran = zuis("not a url", &["ls"], "").await;
    assert_eq!(ran.code, 2, "{}", ran.err);
}

#[tokio::test]
async fn t14_no_server_is_exit_3() {
    for args in [
        &["ls"][..],
        &["send", "a", "hi"],
        &["keys", "a", "y"],
        &["keys", "a", "y", "--epoch", "1"],
    ] {
        let ran = zuis("http://127.0.0.1:1", args, "").await;
        assert_eq!(ran.code, 3, "{args:?}: {}", ran.err);
        assert!(ran.err.contains("is zuisd running at"), "{}", ran.err);
    }
}

#[tokio::test]
async fn t14_an_uncertain_send_is_exit_4() {
    let s = serve().await;
    s.ready("a").await;
    s.engine.0.lock().expect("lock").submit_error = Some(EngineError::Timeout);
    let ran = s.run(&["send", "a", "hi"]).await;
    assert_eq!(ran.code, 4, "{}", ran.err);
    assert!(ran.out.starts_with("uncertain "), "{}", ran.out);
    assert!(ran.err.contains("zuis peek a"), "{}", ran.err);
    let ran = s.run(&["--json", "send", "a", "hi"]).await;
    assert_eq!(ran.code, 4);
    assert_eq!(Server::json(&ran.out)["outcome"], "uncertain");
}

#[tokio::test]
async fn t14_ls_shows_every_page() {
    let s = serve().await;
    for i in 0..60 {
        s.ok(&["create", &format!("b{i:02}"), "--profile", "claude"])
            .await;
    }
    assert_eq!(s.ok(&["ls"]).await.lines().count(), 61);
    let all = Server::json(&s.ok(&["ls", "--json"]).await);
    assert_eq!(all["items"].as_array().expect("items").len(), 60);
    assert_eq!(all["next"], Value::Null);
    let some = Server::json(&s.ok(&["--json", "ls", "--search", "b5"]).await);
    assert_eq!(some["items"].as_array().expect("items").len(), 10);
}

/// What the stub was asked: the first line of each request.
type Asked = Arc<Mutex<Vec<String>>>;

/// Answers each request with `reply(first line)`; `None` hangs up.
async fn stub(reply: impl Fn(&str) -> Option<String> + Send + 'static) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let asked = Asked::default();
    let seen = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            // The requests here are small enough to arrive at once.
            let mut request = vec![0; 8192];
            let n = stream.read(&mut request).await.expect("read");
            let request = String::from_utf8_lossy(&request[..n]);
            let line = request.lines().next().unwrap_or_default().to_owned();
            seen.lock().expect("lock").push(line.clone());
            if let Some(body) = reply(&line) {
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(answer.as_bytes()).await.expect("write");
            }
        }
    });
    (url, asked)
}

fn bot(status: &str, home: &str) -> String {
    named("a", status, status, home)
}

fn named(name: &str, status: &str, reason: &str, home: &str) -> String {
    json!({
        "name": name, "profile": "p", "home": home, "epoch": 3,
        "status": status, "reason": reason,
        "provider": "sdk", "kind": "later", "agent": {}, "created_at": "2026-01-01T00:00:00Z", "last_active_at": null, "machine": "m", "later": 1
    })
    .to_string()
}

#[tokio::test]
async fn t17_the_cli_shows_values_it_does_not_know() {
    // Laid out as no JSON writer here would, to show it is passed on untouched.
    let page = format!(
        r#"{{ "next": null,  "items": [{}] }}"#,
        bot("sleeping", "/srv/a")
    );
    let body = page.clone();
    let (url, _) = stub(move |_| Some(body.clone())).await;
    let ran = zuis(&url, &["ls"], "").await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(ran.out.contains("sleeping"), "{}", ran.out);
    // Byte for byte, with the field this version does not have.
    let ran = zuis(&url, &["ls", "--json"], "").await;
    assert_eq!(ran.out, format!("{page}\n"));

    let sent = r#"{"bot":"a","outcome":"queued","bytes":2,"removed_chars":0,"at":"x"}"#;
    let (url, _) = stub(move |_| Some(sent.into())).await;
    let ran = zuis(&url, &["send", "a", "hi"], "").await;
    assert_eq!(ran.code, 4, "{}", ran.err);
    assert_eq!(ran.out, "queued (2 bytes)\n");
}

#[tokio::test]
async fn t27_ls_sorts_by_status_and_shows_a_reason_that_says_more() {
    // Sent by name, the order of the server.
    let bots = [
        ("a", "stopped", "not_running"),
        ("b", "created", "created"),
        ("c", "unknown", "unavailable"),
        ("d", "idle", "ready"),
        ("e", "working", "working"),
        ("f", "sleeping", "dreaming"),
        ("g", "blocked", "blocked"),
        ("h", "stopped", "stopped"),
    ]
    .map(|(name, status, reason)| named(name, status, reason, "/srv/x"));
    let page = format!(r#"{{"items":[{}],"next":null}}"#, bots.join(","));
    let body = page.clone();
    let (url, _) = stub(move |_| Some(body.clone())).await;

    let ran = zuis(&url, &["ls"], "").await;
    let rows: Vec<Vec<&str>> = ran
        .out
        .lines()
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(
        rows[0],
        ["NAME", "STATUS", "REASON", "PROFILE", "KIND", "HOME"]
    );
    let shown: Vec<_> = rows[1..].iter().map(|r| (r[0], r[1], r[2])).collect();
    assert_eq!(
        shown,
        [
            ("g", "blocked", "-"),
            ("e", "working", "-"),
            ("d", "idle", "ready"),
            ("c", "unknown", "unavailable"),
            ("f", "sleeping", "dreaming"),
            ("b", "created", "-"),
            ("a", "stopped", "not_running"),
            ("h", "stopped", "-"),
        ]
    );
    // Both fields, in the order they came.
    let ran = zuis(&url, &["ls", "--json"], "").await;
    assert_eq!(ran.out, format!("{page}\n"));
}

#[tokio::test]
async fn t27_start_and_stop_name_a_reason_that_says_more() {
    for (status, reason, line) in [
        ("idle", "ready", "a: idle (ready, epoch 3)\n"),
        ("stopped", "stopped", "a: stopped (epoch 3)\n"),
    ] {
        let body = named("a", status, reason, "/srv/a");
        let (url, _) = stub(move |_| Some(body.clone())).await;
        let ran = zuis(&url, &["stop", "a"], "").await;
        assert_eq!(ran.out, line, "{}", ran.err);
    }
}

#[tokio::test]
async fn t14_a_lost_answer_is_exit_4_only_when_something_was_typed() {
    let (url, _) = stub(|_| None).await;
    for (args, code) in [
        (&["send", "a", "hi"][..], 4),
        (&["keys", "a", "y", "--epoch", "1"], 4),
        (&["stop", "a"], 3),
        // The look-up of the epoch fails: nothing was typed.
        (&["keys", "a", "y"], 3),
    ] {
        let ran = zuis(&url, args, "").await;
        assert_eq!(ran.code, code, "{args:?}: {}", ran.err);
        assert!(ran.err.contains("look before trying again"), "{}", ran.err);
    }

    let found = bot("ready", "/srv/a");
    let (url, asked) = stub(move |line| line.starts_with("GET").then(|| found.clone())).await;
    let ran = zuis(&url, &["keys", "a", "y"], "").await;
    assert_eq!(ran.code, 4, "{}", ran.err);
    let asked = asked.lock().expect("lock").clone();
    assert!(asked[1].starts_with("POST /v1/bots/a/keys "), "{asked:?}");
}

#[tokio::test]
async fn t14_a_screen_cannot_drive_the_terminal() {
    let nasty = "red\u{1b}[31m\u{9b}2J\u{7}\r\n\tend";
    let screen = json!({ "bot": "a", "text": nasty, "epoch": 1, "at": "x" }).to_string();
    let (url, _) = stub(move |_| Some(screen.clone())).await;
    let ran = zuis(&url, &["peek", "a"], "").await;
    assert_eq!(ran.out, "red[31m2J\n\tend\n");

    let page = format!(
        r#"{{"items":[{}],"next":null}}"#,
        bot("x\u{1b}]0;t\u{7}", "/srv/\nfake")
    );
    let (url, _) = stub(move |_| Some(page.clone())).await;
    let ran = zuis(&url, &["ls"], "").await;
    assert_eq!(ran.out.lines().count(), 2, "{:?}", ran.out);
    assert!(!ran.out.contains(['\u{1b}', '\u{7}']), "{:?}", ran.out);
}

#[tokio::test]
async fn t14_keys_that_may_have_arrived_are_exit_4() {
    let s = serve().await;
    s.ready("a").await;
    s.engine.set(vec![agent(StateHint::Blocked)]);
    let fail = |error| s.engine.0.lock().expect("lock").keys_error = Some(error);
    for error in [EngineError::Timeout, EngineError::Lost] {
        fail(error);
        let ran = s.run(&["keys", "a", "y"]).await;
        assert_eq!(ran.code, 4, "{}", ran.err);
        assert!(ran.err.contains("may have arrived"), "{}", ran.err);
        assert!(ran.err.contains("hint: zuis peek a"), "{}", ran.err);
    }
    fail(EngineError::Lost);
    let ran = s.run(&["keys", "a", "y", "--json"]).await;
    assert_eq!(ran.code, 4);
    assert_eq!(Server::json(&ran.err)["error"]["code"], "engine_failed");

    // Refused by the engine: nothing was typed.
    fail(EngineError::Rejected {
        code: "no".into(),
        message: "no".into(),
    });
    let ran = s.run(&["keys", "a", "y"]).await;
    assert_eq!(ran.code, 1, "{}", ran.err);
}

#[tokio::test]
async fn start_says_what_became_of_its_message() {
    let s = serve().await;
    for name in ["a", "b", "c"] {
        s.ok(&["create", name, "--profile", "claude"]).await;
    }
    let comes_up = |hint| s.engine.play([vec![], vec![agent(hint)]]);

    comes_up(StateHint::Idle);
    let ran = zuis(&s.url, &["start", "a", "-"], "from stdin").await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(ran.out.ends_with("delivered (10 bytes)\n"), "{}", ran.out);

    comes_up(StateHint::Blocked);
    let ran = s.run(&["start", "b", "task"]).await;
    assert_eq!(ran.code, 1);
    assert!(ran.out.starts_with("b: "), "{}", ran.out);
    assert!(
        ran.err.contains("message was not sent: bot_blocked"),
        "{}",
        ran.err
    );
    assert!(ran.err.contains("hint: zuis peek b"), "{}", ran.err);

    comes_up(StateHint::Idle);
    s.engine.0.lock().expect("lock").submit_error = Some(EngineError::Timeout);
    let ran = s.run(&["--json", "start", "c", "task"]).await;
    assert_eq!(ran.code, 4, "{}", ran.err);
    assert_eq!(Server::json(&ran.out)["sent"]["outcome"], "uncertain");
}

#[tokio::test]
async fn start_takes_one_session_or_continue() {
    let s = serve().await;
    s.ok(&["create", "a", "--profile", "claude"]).await;
    let id = "0aa35928-0c6e-4b3b-b033-d066bf6c28ce";
    let ran = s.run(&["start", "a", "--continue", "--session", id]).await;
    assert_eq!(ran.code, 2, "{}", ran.err);
    let ran = s.run(&["start", "a", "--session", id]).await;
    assert_eq!(ran.code, 1);
    assert!(
        ran.err.starts_with("error: session_not_found: "),
        "{}",
        ran.err
    );
}

#[tokio::test]
async fn a_lost_answer_to_a_start_with_a_message_is_exit_4() {
    let (url, _) = stub(|_| None).await;
    for (args, code) in [(&["start", "a", "task"][..], 4), (&["start", "a"], 3)] {
        let ran = zuis(&url, args, "").await;
        assert_eq!(ran.code, code, "{args:?}: {}", ran.err);
    }
    // A zuisd that knows nothing of messages at start.
    let found = bot("idle", "/srv/a");
    let (url, _) = stub(move |_| Some(found.clone())).await;
    let ran = zuis(&url, &["start", "a", "task"], "").await;
    assert_eq!(ran.code, 4, "{}", ran.err);
}
