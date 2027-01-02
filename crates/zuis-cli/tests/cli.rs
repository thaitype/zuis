//! The `zuis` binary against the real router with a fake engine, and against a
//! stub for what a real server does not do on demand.

#[path = "../../zuis-core/tests/support/mod.rs"]
mod support;

mod common;

use std::sync::{Arc, Mutex};

use common::{Ran, zuis, zuis_bare, zuis_env};
use serde_json::{Value, json};
use support::{FakeEngine, agent, stale_idle};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zuis_claude::ClaudeCode;
use zuis_core::Core;
use zuis_core::terminal::{
    EngineError, EngineKind, KindTable, StateHint, TerminalAgent, builtin_profiles,
};
use zuis_server::auth::{Auth, start_local};
use zuis_server::home::HomeDirs;
use zuis_server::http::{App, HostRule, router};
use zuis_server::registry::{ProfileBase, SqliteRegistry};

struct Server {
    dir: tempfile::TempDir,
    /// `ZUIS_HOME` of both: the client file is in `node/state`.
    home: std::path::PathBuf,
    engine: Arc<FakeEngine>,
    url: String,
}

async fn serve() -> Server {
    serve_with(false, false).await
}

/// With the queue of `zuisd`, where a message to a busy bot waits.
async fn serve_queued() -> Server {
    serve_with(false, true).await
}

/// With auth on, as `zuisd` starts it: the client `local` and its file.
async fn serve_auth() -> Server {
    serve_with(true, false).await
}

async fn serve_with(auth_on: bool, queue: bool) -> Server {
    let dir = tempfile::tempdir().expect("dir");
    let engine = Arc::new(FakeEngine::default());
    let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new())]);
    let profiles = builtin_profiles(&kinds).expect("profiles");
    let base_profiles = ProfileBase {
        fixed: profiles,
        kinds: kinds.clone(),
        user_home: dir.path().to_owned(),
    };
    let registry = Arc::new(
        SqliteRegistry::open(
            &dir.path().join("zuis-home/node/state"),
            &[EngineKind("fake")],
            base_profiles,
        )
        .await
        .expect("state"),
    );
    let db = registry.db();
    let logs = Arc::new(zuis_server::logs::Logs::new(db.clone(), 0));
    let runtimes = Arc::new(zuis_core::RuntimeSet::new(vec![Arc::new(
        zuis_server::local::LocalRuntime::new(
            vec![engine.clone()],
            Arc::new(HomeDirs::in_dir(dir.path().join("bots"))),
            dir.path().join("logs"),
        ),
    )]));
    let core = Core::new(
        registry.clone(),
        runtimes.clone(),
        registry.clone(),
        vec![Arc::new(TerminalAgent::new(runtimes, kinds))],
    )
    .with_send_log(logs.clone());
    let core = if queue {
        core.with_queue(Arc::new(zuis_server::queue::Queue::new(registry.db())))
    } else {
        core
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    let hosts = HostRule::any();
    let home = dir.path().join("zuis-home");
    let auth = if auth_on {
        let local = start_local(&db, &home.join("node/state"))
            .await
            .expect("local");
        Auth::on(local.key, db).with_state(home.join("node/state"))
    } else {
        Auth::off(db)
    };
    let routes = router(Arc::new(App::new(
        core,
        vec![engine.clone()],
        hosts,
        auth,
        logs,
    )));
    tokio::spawn(async move { axum::serve(listener, routes).await });
    Server {
        dir,
        home,
        engine,
        url: format!("http://{address}"),
    }
}

impl Server {
    async fn run(&self, args: &[&str]) -> Ran {
        self.with(args, &[]).await
    }

    /// With more variables than the config home.
    async fn with(&self, args: &[&str], env: &[(&str, &str)]) -> Ran {
        let home = self.home.to_str().expect("utf8");
        let mut all = vec![("ZUIS_HOME", home)];
        all.extend_from_slice(env);
        zuis_env(&self.url, args, "", &all).await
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
async fn with_only_the_home_the_address_file_is_enough() {
    let s = serve_auth().await;
    let file = s.home.join("node/state/url");
    std::fs::write(&file, format!("{}\n", s.url)).expect("url");
    let home = [("ZUIS_HOME", s.home.to_str().expect("utf8"))];
    let ran = zuis_bare(&["ls"], "", &home).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(ran.out.starts_with("NAME"), "{}", ran.out);
}

#[tokio::test]
async fn t14_a_bot_from_create_to_remove() {
    let s = serve().await;
    let out = s.ok(&["create", "a", "--profile", "claude"]).await;
    assert!(
        out.starts_with("created a (profile claude, runtime local)\nhome: "),
        "{out}"
    );
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    assert_eq!(s.ok(&["start", "a"]).await, "a: idle (ready, epoch 1)\n");

    let table = s.ok(&["ls"]).await;
    let rows: Vec<Vec<&str>> = table
        .lines()
        .map(|l| l.split_whitespace().take(4).collect())
        .collect();
    assert_eq!(rows[0], ["NAME", "STATUS", "REASON", "WAITS"]);
    assert_eq!(rows[1], ["a", "idle", "ready", "-"]);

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

const AUTH_OFF: &str = r#"{"auth":false,"ways":[],"token_url":null,"oidc":null}"#;

/// Answers each request with `reply(first line)`; `None` hangs up. It says that
/// auth is off, and the question is not in `Asked`.
async fn stub(reply: impl Fn(&str) -> Option<String> + Send + 'static) -> (String, Asked) {
    stub_with(|_| AUTH_OFF.to_owned(), reply).await
}

/// `status(url)` is the answer to `GET /v1/auth/status`, given the stub's own URL.
async fn stub_with(
    status: impl Fn(&str) -> String + Send + 'static,
    reply: impl Fn(&str) -> Option<String> + Send + 'static,
) -> (String, Asked) {
    stub_full(status, move |line, _| reply(line)).await
}

/// `reply` also gets the `Authorization` header of the request, or "".
async fn stub_full(
    status: impl Fn(&str) -> String + Send + 'static,
    reply: impl Fn(&str, &str) -> Option<String> + Send + 'static,
) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let asked = Asked::default();
    let seen = Arc::clone(&asked);
    let own = url.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            // The requests here are small enough to arrive at once.
            let mut request = vec![0; 8192];
            let n = stream.read(&mut request).await.expect("read");
            let request = String::from_utf8_lossy(&request[..n]);
            let line = request.lines().next().unwrap_or_default().to_owned();
            let body = if line.starts_with("GET /v1/auth/status ") {
                Some(status(&own))
            } else {
                seen.lock().expect("lock").push(line.clone());
                let auth = request
                    .lines()
                    .find_map(|l| l.strip_prefix("authorization: "))
                    .unwrap_or_default();
                reply(&line, auth)
            };
            if let Some(body) = body {
                // `!401 <body>` is an answer with that status.
                let (status, body) = match body.strip_prefix('!').and_then(|b| b.split_once(' ')) {
                    Some((code, rest)) => (code.to_owned(), rest.to_owned()),
                    None => ("200".to_owned(), body),
                };
                let answer = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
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
        "provider": "sdk", "kind": "later", "agent": {},
        "runtime": "local", "sandboxed": false,
        "run_as": { "uid": 1000, "same_user": true, "user_namespace": "none" }, "created_at": "2026-01-01T00:00:00Z", "last_active_at": null, "machine": "m", "later": 1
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

    let sent = r#"{"bot":"a","outcome":"held","bytes":2,"removed_chars":0,"at":"x"}"#;
    let (url, _) = stub(move |_| Some(sent.into())).await;
    let ran = zuis(&url, &["send", "a", "hi"], "").await;
    assert_eq!(ran.code, 4, "{}", ran.err);
    assert_eq!(ran.out, "held (2 bytes)\n");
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
    .map(|(name, status, reason)| {
        let waits = r#""name":"g","waiting_for":"draft""#;
        named(name, status, reason, "/srv/x").replace(r#""name":"g""#, waits)
    });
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
        [
            "NAME", "STATUS", "REASON", "WAITS", "PROFILE", "KIND", "RUNTIME", "SANDBOX", "USER",
            "HOME"
        ]
    );
    let shown: Vec<_> = rows[1..].iter().map(|r| (r[0], r[1], r[2], r[3])).collect();
    assert_eq!(
        shown,
        [
            ("g", "blocked", "-", "draft"),
            ("e", "working", "-", "-"),
            ("d", "idle", "ready", "-"),
            ("c", "unknown", "unavailable", "-"),
            ("f", "sleeping", "dreaming", "-"),
            ("b", "created", "-", "-"),
            ("a", "stopped", "not_running", "-"),
            ("h", "stopped", "-", "-"),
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

// ---- @ref CLI-3: which client, and getting a token ----

fn client_file(s: &Server) -> (String, String) {
    let text = std::fs::read_to_string(s.home.join("node/state/client")).expect("client file");
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")))
            .expect(key)
            .to_owned()
    };
    (value("client_id"), value("client_secret"))
}

/// Makes a client as the CLI does, and returns its secret.
async fn add(s: &Server, name: &str) -> String {
    let out = s.ok(&["client", "add", name]).await;
    out.lines()
        .find_map(|l| l.strip_prefix("secret: "))
        .expect("secret line")
        .to_owned()
}

#[tokio::test]
async fn t21_with_auth_on_the_client_file_is_used_and_no_token_is_written() {
    let s = serve_auth().await;
    let mut before: Vec<String> = walk(&s.home);
    before.retain(|f| !f.contains("zuis.db"));
    before.sort();
    assert_eq!(s.ok(&["ls"]).await.lines().count(), 1);
    s.ok(&["create", "a", "--profile", "claude"]).await;
    assert_eq!(s.ok(&["ls"]).await.lines().count(), 2);
    // Only zuisd's own files: the CLI keeps its token in memory.
    let mut files: Vec<String> = walk(&s.home);
    files.retain(|f| !f.contains("zuis.db"));
    files.sort();
    assert!(files.contains(&"node/state/client".to_owned()), "{files:?}");
    assert_eq!(files, before, "the CLI wrote nothing");
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(next) = todo.pop() {
        for entry in std::fs::read_dir(next).expect("dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                todo.push(path);
            } else {
                let relative = path.strip_prefix(dir).expect("inside");
                found.push(relative.to_str().expect("utf8").to_owned());
            }
        }
    }
    found
}

#[tokio::test]
async fn t21_without_a_client_file_or_client_id_it_is_exit_2() {
    let s = serve_auth().await;
    let nowhere = s.dir.path().join("nowhere");
    let missing = zuis_env(
        &s.url,
        &["ls"],
        "",
        &[("ZUIS_HOME", nowhere.to_str().expect("utf8"))],
    )
    .await;
    assert_eq!(missing.code, 2, "{}", missing.err);
    assert!(missing.err.contains("client file"), "{}", missing.err);
    let no_home = zuis_env(&s.url, &["ls"], "", &[]).await;
    assert_eq!(no_home.code, 2, "{}", no_home.err);
    assert!(no_home.err.contains("HOME"), "{}", no_home.err);
}

#[tokio::test]
async fn t21_zuis_client_variables_choose_the_client() {
    let s = serve_auth().await;
    let secret = add(&s, "ci").await;
    let dir = s.dir.path();
    let file = dir.join("ci-secret");
    std::fs::write(&file, format!("{secret}\n")).expect("secret file");
    let file = file.to_str().expect("utf8");

    let by_file = s
        .with(
            &["ls"],
            &[("ZUIS_CLIENT_ID", "ci"), ("ZUIS_CLIENT_SECRET_FILE", file)],
        )
        .await;
    assert_eq!(by_file.code, 0, "{}", by_file.err);
    assert_eq!(by_file.err, "");

    let by_variable = s
        .with(
            &["ls"],
            &[
                ("ZUIS_CLIENT_ID", "ci"),
                ("ZUIS_CLIENT_SECRET", &secret),
                ("ZUIS_CLIENT_ISSUER", "zuisd"),
            ],
        )
        .await;
    assert_eq!(by_variable.code, 0, "{}", by_variable.err);
    assert!(
        by_variable.err.contains("ZUIS_CLIENT_SECRET"),
        "{}",
        by_variable.err
    );
    assert!(
        !by_variable.err.contains(&secret),
        "the secret is not echoed"
    );
}

#[tokio::test]
async fn t21_a_wrong_secret_is_exit_1_and_never_falls_back_to_local() {
    let s = serve_auth().await;
    add(&s, "ci").await;
    // The client file is right, and is not tried.
    let ran = s
        .with(
            &["ls"],
            &[
                ("ZUIS_CLIENT_ID", "ci"),
                ("ZUIS_CLIENT_SECRET", "not-the-secret"),
            ],
        )
        .await;
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(ran.err.contains("invalid_client"), "{}", ran.err);
    assert!(ran.err.contains("ci"), "{}", ran.err);
    assert!(ran.err.contains("ZUIS_CLIENT_SECRET"), "{}", ran.err);
    assert!(ran.err.contains("unset ZUIS_CLIENT_ID"), "{}", ran.err);
    assert!(!ran.err.contains("not-the-secret"), "{}", ran.err);
}

#[tokio::test]
async fn t21_a_client_that_was_turned_off_is_refused_with_exit_1() {
    let s = serve_auth().await;
    let secret = add(&s, "ci").await;
    s.ok(&["client", "disable", "ci"]).await;
    let ran = s
        .with(
            &["ls"],
            &[("ZUIS_CLIENT_ID", "ci"), ("ZUIS_CLIENT_SECRET", &secret)],
        )
        .await;
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(ran.err.contains("ci"), "{}", ran.err);
    s.ok(&["client", "enable", "ci"]).await;
    let again = s
        .with(
            &["ls"],
            &[("ZUIS_CLIENT_ID", "ci"), ("ZUIS_CLIENT_SECRET", &secret)],
        )
        .await;
    assert_eq!(again.code, 0, "{}", again.err);
}

#[tokio::test]
async fn t21_variables_that_do_not_make_one_client_are_exit_2() {
    let s = serve_auth().await;
    let cases: [(&[(&str, &str)], &str); 4] = [
        (&[("ZUIS_CLIENT_ID", "ci")], "neither"),
        (
            &[
                ("ZUIS_CLIENT_ID", "ci"),
                ("ZUIS_CLIENT_SECRET", "s"),
                ("ZUIS_CLIENT_SECRET_FILE", "/f"),
            ],
            "both set",
        ),
        (
            &[
                ("ZUIS_CLIENT_ID", "ci"),
                ("ZUIS_CLIENT_SECRET", "s"),
                ("ZUIS_CLIENT_ISSUER", "other"),
            ],
            "must be zuisd or oidc",
        ),
        (
            &[
                ("ZUIS_CLIENT_ID", "ci"),
                ("ZUIS_CLIENT_SECRET_FILE", "/does/not/exist"),
            ],
            "cannot read",
        ),
    ];
    for (env, said) in cases {
        let ran = s.with(&["ls"], env).await;
        assert_eq!(ran.code, 2, "{env:?}: {}", ran.err);
        assert!(ran.err.contains(said), "{env:?}: {}", ran.err);
    }
    // Read only with a client id: the client file is used.
    let ran = s.with(&["ls"], &[("ZUIS_CLIENT_ISSUER", "other")]).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
}

#[tokio::test]
async fn t44_the_issuer_oidc_needs_a_provider_that_zuisd_knows() {
    let s = serve_auth().await;
    // This zuisd has no OIDC: there is no token URL of a provider to go to.
    let ran = s
        .with(
            &["ls"],
            &[
                ("ZUIS_CLIENT_ID", "ci"),
                ("ZUIS_CLIENT_SECRET", "s"),
                ("ZUIS_CLIENT_ISSUER", "oidc"),
            ],
        )
        .await;
    assert_eq!(ran.code, 3, "{}", ran.err);
    assert!(ran.err.contains("the identity provider"), "{}", ran.err);
    assert!(ran.err.contains("issuer oidc"), "{}", ran.err);
}

#[tokio::test]
async fn t21_with_auth_off_no_token_is_asked_for() {
    let s = serve().await;
    // A secret that would be refused, and no client file: neither is looked at.
    let ran = s
        .with(
            &["ls"],
            &[("ZUIS_CLIENT_ID", "ci"), ("ZUIS_CLIENT_SECRET", "wrong")],
        )
        .await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(s.ok(&["auth", "status"]).await, "auth: off\n");
}

#[tokio::test]
async fn t21_auth_status_says_which_client_this_is() {
    let s = serve_auth().await;
    let out = s.ok(&["auth", "status"]).await;
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "auth: on");
    assert_eq!(lines[1], "ways: token, password");
    assert!(
        lines[2].starts_with("token url: http://127.0.0.1:"),
        "{out}"
    );
    assert!(lines[3].starts_with("client: local (secret from "), "{out}");
    let chosen = s
        .with(
            &["auth", "status"],
            &[("ZUIS_CLIENT_ID", "ci"), ("ZUIS_CLIENT_SECRET_FILE", "/s")],
        )
        .await;
    assert_eq!(chosen.code, 0, "{}", chosen.err);
    assert!(
        chosen
            .out
            .contains("client: ci (secret from ZUIS_CLIENT_SECRET_FILE /s"),
        "{}",
        chosen.out
    );
    let json = Server::json(&s.ok(&["--json", "auth", "status"]).await);
    assert_eq!(json["auth"], true);
}

/// The first three cells of a row of `client ls`.
async fn state_of(s: &Server, name: &str) -> Vec<String> {
    let listed = s.ok(&["client", "ls"]).await;
    let row = listed.lines().find(|l| l.starts_with(&format!("{name} ")));
    row.expect("row")
        .split_whitespace()
        .take(3)
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn t21_clients_are_made_listed_turned_off_and_rotated() {
    let s = serve_auth().await;
    let made = s.ok(&["client", "add", "ci"]).await;
    assert!(made.starts_with("made client ci\nsecret: "), "{made}");
    let secret = made.lines().nth(1).and_then(|l| l.strip_prefix("secret: "));
    assert!(secret.is_some_and(|s| s.len() >= 32), "{made}");
    let listed = s.ok(&["client", "ls"]).await;
    let rows: Vec<Vec<&str>> = listed
        .lines()
        .map(|l| l.split_whitespace().take(3).collect())
        .collect();
    assert_eq!(rows[0], ["NAME", "STATE", "GENERATION"]);
    assert_eq!(rows[1], ["ci", "enabled", "1"]);
    assert_eq!(rows[2], ["local", "enabled", "1"]);
    assert!(!listed.contains(secret.expect("secret")), "no secret in ls");

    assert_eq!(s.ok(&["client", "disable", "ci"]).await, "ci: disabled\n");
    assert_eq!(state_of(&s, "ci").await, ["ci", "disabled", "1"]);
    assert_eq!(s.ok(&["client", "enable", "ci"]).await, "ci: enabled\n");
    let rotated = s.run(&["client", "rotate", "ci"]).await;
    assert_eq!(rotated.code, 0, "{}", rotated.err);
    assert!(
        rotated
            .out
            .starts_with("new secret for client ci\nsecret: ")
    );
    assert!(rotated.err.contains("old tokens stop working"));
    assert_eq!(state_of(&s, "ci").await, ["ci", "enabled", "2"]);
    let json = Server::json(&s.ok(&["--json", "client", "ls"]).await);
    assert_eq!(json["items"].as_array().expect("items").len(), 2);
}

#[tokio::test]
async fn t21_client_commands_say_what_went_wrong() {
    let s = serve_auth().await;
    s.ok(&["client", "add", "ci"]).await;
    let taken = s.run(&["client", "add", "ci"]).await;
    assert_eq!(taken.code, 1);
    assert!(taken.err.contains("client_exists"), "{}", taken.err);
    let bad = s.run(&["client", "add", "Not Ok"]).await;
    assert_eq!(bad.code, 1);
    assert!(bad.err.contains("invalid_request"), "{}", bad.err);
    let unknown = s.run(&["client", "rotate", "nobody"]).await;
    assert_eq!(unknown.code, 1);
    assert!(unknown.err.contains("client_not_found"), "{}", unknown.err);
    assert!(
        unknown.err.contains("hint: zuis client ls"),
        "{}",
        unknown.err
    );
    let json = s.run(&["--json", "client", "add", "ci"]).await;
    assert_eq!(json.code, 1);
    assert_eq!(Server::json(&json.err)["error"]["code"], "client_exists");
    let dots = s.run(&["client", "disable", ".."]).await;
    assert_eq!(dots.code, 2, "{}", dots.err);
}

#[tokio::test]
async fn t21_rotating_local_leaves_the_client_file_right() {
    let s = serve_auth().await;
    let before = client_file(&s);
    // The token that did this ends with it; the file zuisd wrote does not.
    s.ok(&["client", "rotate", "local"]).await;
    let after = client_file(&s);
    assert_eq!(before.0, after.0);
    assert_ne!(before.1, after.1);
    assert_eq!(s.ok(&["ls"]).await.lines().count(), 1);
}

#[tokio::test]
async fn t21_local_stays_while_it_is_the_only_way_in() {
    let s = serve_auth().await;
    let ran = s.run(&["client", "disable", "local"]).await;
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("client_in_use"), "{}", ran.err);
    assert!(
        ran.err.contains("hint: make or enable another client"),
        "{}",
        ran.err
    );
}

#[tokio::test]
async fn t21_an_issuer_that_does_not_answer_is_exit_3() {
    let (url, _) = stub_with(
        |_| {
            // Nothing listens at port 1.
            r#"{"auth":true,"ways":["token"],"token_url":"http://127.0.0.1:1/v1/auth/token","oidc":null}"#
                .to_owned()
        },
        |_| None,
    )
    .await;
    let ran = zuis_env(
        &url,
        &["ls"],
        "",
        &[("ZUIS_CLIENT_ID", "ci"), ("ZUIS_CLIENT_SECRET", "s")],
    )
    .await;
    assert_eq!(ran.code, 3, "{}", ran.err);
}

#[tokio::test]
async fn t21_a_401_later_is_exit_1_and_names_the_client() {
    let (url, asked) = stub_with(
        |own| {
            format!(
                r#"{{"auth":true,"ways":["token"],"token_url":"{own}/v1/auth/token","oidc":null}}"#
            )
        },
        |line| {
            Some(if line.starts_with("POST /v1/auth/token") {
                json!({"access_token": "t", "token_type": "Bearer", "expires_in": 900}).to_string()
            } else {
                let error =
                    json!({"code": "unauthenticated", "message": "no", "retry_safe": false});
                format!("!401 {}", json!({ "error": error }))
            })
        },
    )
    .await;
    let ran = zuis_env(
        &url,
        &["ls"],
        "",
        &[("ZUIS_CLIENT_ID", "ci"), ("ZUIS_CLIENT_SECRET", "s")],
    )
    .await;
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(ran.err.contains("unauthenticated"), "{}", ran.err);
    assert!(
        ran.err.contains("ci (secret from ZUIS_CLIENT_SECRET"),
        "{}",
        ran.err
    );
    let seen = asked.lock().expect("lock").clone();
    assert!(seen[0].starts_with("POST /v1/auth/token"), "{seen:?}");
    assert!(seen[1].starts_with("GET /v1/bots"), "{seen:?}");
}

// ---- the browser's side, from the command line ----

const PASSWORD: &str = "a long enough password";

impl Server {
    async fn with_input(&self, args: &[&str], input: &str) -> Ran {
        let home = self.home.to_str().expect("utf8");
        zuis_env(&self.url, args, input, &[("ZUIS_HOME", home)]).await
    }

    /// The setup code that `zuis auth setup-code` prints.
    async fn setup_code(&self) -> String {
        let out = self.ok(&["auth", "setup-code"]).await;
        out.strip_prefix("setup code: ")
            .expect("a code")
            .trim()
            .to_owned()
    }

    /// Sets the password with a code, as a browser does. Returns its cookie.
    async fn browser(&self) -> String {
        let body = json!({"code": self.setup_code().await, "password": PASSWORD});
        let answer = zuis_api::tls::client()
            .post(format!("{}/v1/auth/setup", self.url))
            .json(&body)
            .send()
            .await
            .expect("setup");
        assert_eq!(answer.status(), 200);
        let cookie = answer.headers()["set-cookie"].to_str().expect("cookie");
        cookie.split(';').next().expect("pair").to_owned()
    }

    async fn browser_gets(&self, cookie: &str, path: &str) -> u16 {
        zuis_api::tls::client()
            .get(format!("{}{path}", self.url))
            .header("cookie", cookie)
            .send()
            .await
            .expect("get")
            .status()
            .as_u16()
    }

    async fn login(&self, password: &str) -> u16 {
        zuis_api::tls::client()
            .post(format!("{}/v1/auth/login", self.url))
            .json(&json!({ "password": password }))
            .send()
            .await
            .expect("login")
            .status()
            .as_u16()
    }
}

#[tokio::test]
async fn t43_a_setup_code_from_the_cli_sets_the_first_password() {
    let s = serve_auth().await;
    let code = s.setup_code().await;
    assert_eq!(code.len(), 8, "{code}");
    let cookie = s.browser().await;
    assert_eq!(s.browser_gets(&cookie, "/v1/bots").await, 200);
    let json = Server::json(&s.ok(&["--json", "auth", "setup-code"]).await);
    assert_eq!(json["code"].as_str().map(str::len), Some(8));
}

#[tokio::test]
async fn t43_the_password_is_changed_from_standard_input_or_from_files() {
    let s = serve_auth().await;
    let cookie = s.browser().await;
    let new = "the new password!";
    let ran = s
        .with_input(&["auth", "password"], &format!("{PASSWORD}\n{new}\n"))
        .await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(ran.out, "password changed; every browser session ended\n");
    assert!(!ran.err.contains(PASSWORD) && !ran.err.contains(new));
    assert_eq!(
        s.browser_gets(&cookie, "/v1/bots").await,
        401,
        "its sessions ended"
    );
    assert_eq!(s.login(new).await, 200);

    // A wrong current password: nothing changes, and it is not exit 2.
    let wrong = s
        .with_input(
            &["auth", "password"],
            "not the password\nanother new password\n",
        )
        .await;
    assert_eq!(wrong.code, 1, "{}", wrong.err);
    assert!(wrong.err.contains("invalid_request"), "{}", wrong.err);
    // Standard input that ends too soon is a mistake of the caller.
    let short = s.with_input(&["auth", "password"], "only one line\n").await;
    assert_eq!(short.code, 2, "{}", short.err);

    let dir = s.dir.path();
    let (old, next) = (dir.join("old"), dir.join("next"));
    std::fs::write(&old, format!("{new}\nignored second line\n")).expect("file");
    std::fs::write(&next, "from a file, again\n").expect("file");
    let files = [old.to_str().expect("utf8"), next.to_str().expect("utf8")];
    // The wait after the failed try above has to pass first.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let by_file = s
        .run(&[
            "auth",
            "password",
            "--current-file",
            files[0],
            "--new-file",
            files[1],
        ])
        .await;
    assert_eq!(by_file.code, 0, "{}", by_file.err);
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    assert_eq!(s.login("from a file, again").await, 200);
}

#[tokio::test]
async fn t43_sign_out_all_ends_every_browser_session() {
    let s = serve_auth().await;
    let cookie = s.browser().await;
    assert_eq!(s.browser_gets(&cookie, "/v1/bots").await, 200);
    assert_eq!(
        s.ok(&["auth", "sign-out-all"]).await,
        "every browser session ended\n"
    );
    assert_eq!(s.browser_gets(&cookie, "/v1/bots").await, 401);
    // The CLI is a client, not a session: it goes on.
    assert_eq!(s.ok(&["ls"]).await.lines().count(), 1);
}

#[tokio::test]
async fn t43_the_log_is_printed_newest_first() {
    let s = serve_auth().await;
    s.ok(&["create", "a", "--profile", "claude"]).await;
    s.ok(&["client", "add", "ci"]).await;
    // Each run of zuis asked for a token too, and that is a row.
    let out = s.ok(&["auth", "log", "-n", "10"]).await;
    let rows: Vec<Vec<&str>> = out
        .lines()
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(&rows[0][..4], ["AT", "VIA", "ACTOR", "ACTION"]);
    let at = |route: &str| rows.iter().position(|r| r.get(4) == Some(&route));
    let (client, bot) = (at("/v1/auth/clients"), at("/v1/bots"));
    assert!(client.is_some() && bot.is_some(), "{out}");
    assert!(client < bot, "newest first: {out}");
    let row = &rows[client.expect("row")];
    assert_eq!(
        &row[1..5],
        ["client-local", "local", "POST", "/v1/auth/clients"]
    );
    assert!(row[0].ends_with('Z'), "{out}");
    assert_eq!(s.ok(&["auth", "log", "-n", "2"]).await.lines().count(), 3);
    let json = Server::json(&s.ok(&["--json", "auth", "log"]).await);
    assert!(json["items"].as_array().is_some_and(|i| i.len() >= 2));
    let bad = s.run(&["auth", "log", "-n", "0"]).await;
    assert_eq!(bad.code, 1, "{}", bad.err);
    assert!(bad.err.contains("invalid_request"), "{}", bad.err);
}

// ---- @ref CLI-3: ZUIS_HOME ----

#[tokio::test]
async fn t21_a_relative_zuis_home_is_exit_2_naming_the_variable() {
    let s = serve_auth().await;
    let ran = zuis_env(
        &s.url,
        &["ls"],
        "",
        &[("HOME", "/nonexistent"), ("ZUIS_HOME", "relative")],
    )
    .await;
    assert_eq!(ran.code, 2, "{}", ran.err);
    assert!(
        ran.err.contains("ZUIS_HOME") && ran.err.contains("absolute"),
        "{}",
        ran.err
    );
}

#[tokio::test]
async fn t21_without_zuis_home_the_client_file_is_under_home_dot_zuis() {
    let s = serve_auth().await;
    let user = s.dir.path().join("user");
    let file = user.join(".zuis/node/state/client");
    std::fs::create_dir_all(file.parent().expect("dir")).expect("dir");
    std::fs::copy(s.home.join("node/state/client"), &file).expect("copy");
    let home = user.to_str().expect("utf8");
    let ran = zuis_env(&s.url, &["ls"], "", &[("HOME", home)]).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    // The variable of 0.5 places nothing now.
    let other = [
        ("HOME", s.dir.path().to_str().expect("utf8")),
        ("XDG_CONFIG_HOME", home),
    ];
    let ran = zuis_env(&s.url, &["ls"], "", &other).await;
    assert_eq!(ran.code, 2, "{}", ran.err);
}

#[tokio::test]
async fn t21_when_only_the_file_of_0_5_is_there_the_message_says_to_start_zuisd_0_6() {
    let s = serve_auth().await;
    let user = s.dir.path().join("user");
    let old = user.join(".config/zuis/client");
    std::fs::create_dir_all(old.parent().expect("dir")).expect("dir");
    std::fs::copy(s.home.join("node/state/client"), &old).expect("copy");
    let home = user.to_str().expect("utf8");
    let ran = zuis_env(&s.url, &["ls"], "", &[("HOME", home)]).await;
    assert_eq!(ran.code, 2, "{}", ran.err);
    assert!(
        ran.err.contains("start zuisd 0.6") && ran.err.contains(&old.display().to_string()),
        "{}",
        ran.err
    );
    assert!(
        ran.err
            .contains(&user.join(".zuis/node/state/client").display().to_string()),
        "says where it looked: {}",
        ran.err
    );
    // With neither file there, no such hint.
    std::fs::remove_file(&old).expect("remove");
    let ran = zuis_env(&s.url, &["ls"], "", &[("HOME", home)]).await;
    assert_eq!(ran.code, 2, "{}", ran.err);
    assert!(!ran.err.contains("start zuisd 0.6"), "{}", ran.err);
}

/// With auth off nobody proved anything: the way is `none`, which is a person.
#[tokio::test]
async fn a_send_with_auth_off_is_a_row_of_a_person_with_via_none() {
    let s = serve().await;
    s.ready("a").await;
    s.ok(&["send", "a", "hello"]).await;
    let client = zuis_api::Client::new(&s.url).expect("client");
    let all = client
        .logs(&zuis_api::LogsQuery::default())
        .await
        .expect("logs");
    assert_eq!(all.entries.len(), 1);
    let entry = &all.entries[0];
    assert_eq!(
        (
            entry.via.as_str(),
            entry.actor.as_deref(),
            entry.from_bot.as_deref()
        ),
        ("none", None, None)
    );
    assert_eq!((entry.bot.as_str(), entry.text.as_str()), ("a", "hello"));
    let by = |sender: &str| zuis_api::LogsQuery {
        sender: Some(sender.into()),
        ..Default::default()
    };
    assert_eq!(
        client.logs(&by("person")).await.expect("p").entries.len(),
        1
    );
    assert_eq!(
        client.logs(&by("program")).await.expect("p").entries.len(),
        0
    );
    assert_eq!(client.logs(&by("bot")).await.expect("p").entries.len(), 0);
}

// ---- zuis logs, and ZUIS_BOT (@ref CLI-1, @ref CLI-2) ----

fn entry(id: i64, from: Option<&str>, via: &str, actor: Option<&str>, text: &str) -> Value {
    json!({
        "id": id, "ts": format!("2026-12-25T10:00:{id:02}.000000000Z"), "via": via,
        "actor": actor, "from_bot": from, "bot": "a", "text": text,
        "state": "delivered", "error": null, "later": 1
    })
}

fn page(epoch: &str, entries: &[Value], has_more: bool, next: i64) -> String {
    json!({"epoch": epoch, "entries": entries, "has_more": has_more, "next": next.to_string()})
        .to_string()
}

/// The parameters of `GET /v1/logs?...` as a request line gives them.
fn query_of(line: &str) -> std::collections::BTreeMap<String, String> {
    let target = line.split(' ').nth(1).expect("target");
    let url = reqwest::Url::parse(&format!("http://x{target}")).expect("url");
    assert_eq!(url.path(), "/v1/logs", "{line}");
    url.query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    list.iter()
        .map(|(k, v)| ((*k).into(), (*v).into()))
        .collect()
}

#[tokio::test]
async fn every_flag_of_logs_is_a_parameter_and_the_default_is_50_rows() {
    let (url, asked) = stub(|_| Some(page("e1", &[], false, 0))).await;
    let ran = zuis(&url, &["logs"], "").await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    let ran = zuis(
        &url,
        &[
            "logs",
            "--bot",
            "ann",
            "--from-bot",
            "zed",
            "--sender",
            "person,bot",
            "-n",
            "7",
        ],
        "",
    )
    .await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    let ran = zuis(&url, &["logs", "-n", "1000"], "").await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    let asked = asked.lock().expect("lock").clone();
    assert_eq!(query_of(&asked[0]), pairs(&[("limit", "50")]));
    assert_eq!(
        query_of(&asked[1]),
        pairs(&[
            ("limit", "7"),
            ("bot", "ann"),
            ("from_bot", "zed"),
            ("sender", "person,bot")
        ])
    );
    assert_eq!(query_of(&asked[2]), pairs(&[("limit", "1000")]));
}

#[tokio::test]
async fn a_row_count_zuisd_refuses_is_exit_1_and_a_bad_flag_is_exit_2() {
    let s = serve().await;
    for n in ["0", "1001"] {
        let ran = s.run(&["logs", "-n", n]).await;
        assert_eq!(ran.code, 1, "{n}: {}", ran.err);
        assert!(ran.err.contains("invalid_request"), "{}", ran.err);
    }
    let ran = s.run(&["logs", "--sender", "robot"]).await;
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert_eq!(s.run(&["logs", "-n", "x"]).await.code, 2);
    assert_eq!(s.run(&["logs", "--nope"]).await.code, 2);
}

#[tokio::test]
async fn the_table_has_the_columns_the_three_forms_of_from_and_a_dash_for_nothing() {
    let rows = [
        entry(1, Some("zed"), "client-local", Some("ci"), "from a bot"),
        entry(2, None, "client-local", Some("ci"), "from a program"),
        entry(3, None, "none", None, "from a person"),
        entry(4, None, "web-oidc", Some("sub-9"), ""),
        entry(
            5,
            None,
            "none",
            None,
            "two\nlines\r\nand \x1b[31mcolour\x07 and\ttab",
        ),
    ];
    let body = page("e1", &rows, false, 5);
    let (url, _) = stub(move |_| Some(body.clone())).await;
    let ran = zuis(&url, &["logs"], "").await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    let expected = "\
ID  AT                             FROM              BOT  STATE      TEXT
1   2026-12-25T10:00:01.000000000Z  bot:zed           a    delivered  from a bot
2   2026-12-25T10:00:02.000000000Z  client-local/ci   a    delivered  from a program
3   2026-12-25T10:00:03.000000000Z  none              a    delivered  from a person
4   2026-12-25T10:00:04.000000000Z  web-oidc/sub-9    a    delivered  -
5   2026-12-25T10:00:05.000000000Z  none              a    delivered  two⏎lines⏎and [31mcolour and tab
";
    let lines = |t: &str| {
        t.lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
    };
    assert_eq!(lines(&ran.out), lines(expected), "{}", ran.out);
    assert!(
        !ran.out.chars().any(|c| c.is_control() && c != '\n'),
        "{:?}",
        ran.out
    );
    assert!(ran.out.starts_with("ID "), "the header is first");
    // Each row is one line.
    assert_eq!(ran.out.lines().count(), 6);
}

#[tokio::test]
async fn json_is_one_entry_per_line_as_zuisd_sent_it() {
    let rows = [
        entry(1, Some("zed"), "client-local", Some("ci"), "a\nb"),
        entry(2, None, "none", None, "x"),
    ];
    let body = page("e1", &rows, false, 2);
    let (url, _) = stub(move |_| Some(body.clone())).await;
    let ran = zuis(&url, &["--json", "logs"], "").await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    let lines: Vec<&str> = ran.out.lines().collect();
    assert_eq!(lines.len(), 2, "{}", ran.out);
    let first: Value = serde_json::from_str(lines[0]).expect("json");
    assert_eq!(first, rows[0], "unknown fields and newlines are kept");
    assert_eq!(
        serde_json::from_str::<Value>(lines[1]).expect("json"),
        rows[1]
    );
    // No entries: nothing, not a header.
    let (url, _) = stub(|_| Some(page("e1", &[], false, 0))).await;
    assert_eq!(zuis(&url, &["--json", "logs"], "").await.out, "");
    let ran = zuis(&url, &["logs"], "").await;
    assert_eq!(ran.out.split_whitespace().next(), Some("ID"));
    assert_eq!(ran.out.lines().count(), 1);
}

/// Reads lines from the child until `count` came or `limit` passed, then stops it.
fn follow_lines(mut child: std::process::Child, count: usize) -> (Vec<String>, Option<i32>) {
    use std::io::BufRead;
    let stdout = child.stdout.take().expect("stdout");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut lines = Vec::new();
    while lines.len() < count {
        match rx.recv_timeout(std::time::Duration::from_secs(15)) {
            Ok(line) => lines.push(line),
            Err(_) => break,
        }
    }
    // Anything more that comes in a moment: a row printed twice would show.
    let until = std::time::Instant::now() + std::time::Duration::from_millis(1500);
    while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(line) => lines.push(line),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let code = child.wait().ok().and_then(|s| s.code());
    (lines, code)
}

#[tokio::test]
async fn follow_polls_with_next_and_the_epoch_and_prints_only_new_rows() {
    let polls = Arc::new(Mutex::new(0));
    let seen = Arc::clone(&polls);
    let (url, asked) = stub(move |line| {
        let q = query_of(line);
        *seen.lock().expect("lock") += 1;
        Some(match q.get("after").map(String::as_str) {
            None => page(
                "e1",
                &[
                    entry(1, None, "none", None, "one"),
                    entry(2, None, "none", None, "two"),
                ],
                false,
                2,
            ),
            Some("2") => page("e1", &[entry(3, None, "none", None, "three")], false, 3),
            Some(other) => page("e1", &[], false, other.parse().expect("cursor")),
        })
    })
    .await;
    let child = common::spawn(
        &url,
        &[
            "logs", "--follow", "--bot", "a", "-n", "2", "--sender", "person",
        ],
        &[],
    );
    // The header and three rows, and nothing twice.
    let (lines, _) = tokio::task::spawn_blocking(move || follow_lines(child, 4))
        .await
        .expect("join");
    let texts: Vec<String> = lines
        .iter()
        .map(|l| l.split_whitespace().last().unwrap_or("").to_owned())
        .collect();
    assert_eq!(texts, ["TEXT", "one", "two", "three"], "{lines:?}");
    let asked = asked.lock().expect("lock").clone();
    assert_eq!(
        query_of(&asked[0]),
        pairs(&[("limit", "2"), ("bot", "a"), ("sender", "person")])
    );
    // Then by the cursor and the epoch it was given; the filters stay, and the
    // limit is the most a poll can take.
    let filters = [
        ("bot", "a"),
        ("sender", "person"),
        ("epoch", "e1"),
        ("limit", "1000"),
    ];
    let mut second = filters.to_vec();
    second.push(("after", "2"));
    assert_eq!(query_of(&asked[1]), pairs(&second));
    let mut third = filters.to_vec();
    third.push(("after", "3"));
    assert_eq!(query_of(&asked[2]), pairs(&third));
    assert!(asked.len() >= 3);
}

#[tokio::test]
async fn follow_that_hears_more_rows_waiting_asks_again_at_once() {
    let (url, _) = stub(|line| {
        let q = query_of(line);
        Some(match q.get("after").map(String::as_str) {
            None => page("e1", &[entry(1, None, "none", None, "one")], true, 1),
            Some("1") => page("e1", &[entry(2, None, "none", None, "two")], true, 2),
            Some("2") => page("e1", &[entry(3, None, "none", None, "three")], false, 3),
            Some(other) => page("e1", &[], false, other.parse().expect("cursor")),
        })
    })
    .await;
    let started = std::time::Instant::now();
    let child = common::spawn(&url, &["--json", "logs", "--follow"], &[]);
    let (lines, _) = tokio::task::spawn_blocking(move || follow_lines(child, 3))
        .await
        .expect("join");
    assert_eq!(lines.len(), 3, "{lines:?}");
    // One reply took no pause: the whole took well under three polls' worth.
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[tokio::test]
async fn follow_starts_again_from_the_newest_page_when_the_log_was_reset() {
    let reset = r#"!409 {"error":{"code":"logs_reset","message":"another","retry_safe":false,"detail":"e2"}}"#;
    // The reset answers the second request; the third is the newest page of e2.
    let count = Arc::new(Mutex::new(0));
    let n = Arc::clone(&count);
    let (url2, asked2) = stub(move |line| {
        let q = query_of(line);
        let mut n = n.lock().expect("lock");
        *n += 1;
        Some(match *n {
            1 => page("e1", &[entry(7, None, "none", None, "old")], false, 7),
            2 => {
                assert_eq!(q.get("epoch").map(String::as_str), Some("e1"));
                reset.to_owned()
            }
            3 => {
                assert!(
                    !q.contains_key("epoch") && !q.contains_key("after"),
                    "{q:?}"
                );
                page("e2", &[entry(1, None, "none", None, "fresh")], false, 1)
            }
            _ => {
                assert_eq!(q.get("epoch").map(String::as_str), Some("e2"), "{q:?}");
                assert_eq!(q.get("after").map(String::as_str), Some("1"));
                page("e2", &[], false, 1)
            }
        })
    })
    .await;
    let child = common::spawn(&url2, &["--json", "logs", "--follow", "--bot", "a"], &[]);
    let (lines, _) = tokio::task::spawn_blocking(move || follow_lines(child, 2))
        .await
        .expect("join");
    let texts: Vec<String> = lines
        .iter()
        .map(|l| {
            serde_json::from_str::<Value>(l).expect("json")["text"]
                .as_str()
                .expect("t")
                .to_owned()
        })
        .collect();
    assert_eq!(texts, ["old", "fresh"], "{lines:?}");
    let asked = asked2.lock().expect("lock").clone();
    // The newest page keeps the filters and the row count it started with.
    assert_eq!(
        query_of(&asked[2]).get("bot").map(String::as_str),
        Some("a")
    );
}

#[tokio::test]
async fn a_reader_that_closes_the_output_early_is_not_an_error() {
    // Every poll brings a new row, so only the closed pipe can end it.
    let n = Arc::new(Mutex::new(0));
    let (url, _) = stub(move |_| {
        let mut n = n.lock().expect("lock");
        *n += 1;
        Some(page(
            "e1",
            &[entry(*n, None, "none", None, "row")],
            false,
            *n,
        ))
    })
    .await;
    let mut child = common::spawn(&url, &["--json", "logs", "--follow"], &[]);
    let done = tokio::task::spawn_blocking(move || {
        use std::io::BufRead;
        let stdout = child.stdout.take().expect("stdout");
        let mut first = String::new();
        std::io::BufReader::new(stdout)
            .read_line(&mut first)
            .expect("line");
        // Closing the read end is all `| head -1` does.
        let start = std::time::Instant::now();
        loop {
            if let Some(status) = child.try_wait().expect("wait") {
                return (status.code(), first);
            }
            if start.elapsed() > std::time::Duration::from_secs(15) {
                let _ = child.kill();
                return (None, first);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    })
    .await
    .expect("join");
    assert!(done.1.contains("\"row\""), "{done:?}");
    assert_eq!(done.0, Some(0), "it left by itself, and with 0");
}

#[tokio::test]
async fn follow_stops_with_the_exit_code_of_what_went_wrong() {
    let n = Arc::new(Mutex::new(0));
    let (url, _) = stub(move |_| {
        let mut n = n.lock().expect("lock");
        *n += 1;
        if *n == 1 {
            Some(page("e1", &[], false, 0))
        } else {
            Some(r#"!500 {"error":{"code":"internal","message":"boom","retry_safe":false}}"#.into())
        }
    })
    .await;
    let ran = zuis(&url, &["logs", "--follow"], "").await;
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(ran.err.contains("internal"), "{}", ran.err);
}

async fn rows_of(s: &Server) -> Vec<(String, Option<String>)> {
    let client = zuis_api::Client::new(&s.url).expect("client");
    let all = client
        .logs(&zuis_api::LogsQuery::default())
        .await
        .expect("logs");
    all.entries
        .into_iter()
        .map(|e| (e.text, e.from_bot))
        .collect()
}

#[tokio::test]
async fn zuis_bot_is_the_from_bot_of_send_and_of_a_start_with_a_message() {
    let s = serve().await;
    s.ready("a").await;
    for (bot, text) in [(Some("zed"), "set"), (Some(""), "empty"), (None, "unset")] {
        s.engine.script().submitted.clear();
        let ran = run(&s, &["send", "a", text], bot).await;
        assert_eq!(ran.code, 0, "{}", ran.err);
    }
    // A start with a message, on bots that were only made.
    for name in ["b", "c", "d"] {
        s.ok(&["create", name, "--profile", "claude"]).await;
    }
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    let ran = run(&s, &["start", "b", "hello"], Some("amy")).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    let ran = run(&s, &["start", "c", "quiet"], Some("")).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    // A start with no message sends none, so there is nothing to label.
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    let ran = run(&s, &["start", "d"], Some("amy")).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(
        rows_of(&s).await,
        [
            ("set".into(), Some("zed".into())),
            ("empty".into(), None),
            ("unset".into(), None),
            ("hello".into(), Some("amy".into())),
            ("quiet".into(), None),
        ]
    );
    // And it reached the agent as the tag.
    let typed = s.engine.script().submitted.clone();
    assert!(
        typed.iter().any(|t| t == "<sender>amy</sender>\nhello"),
        "{typed:?}"
    );
}

#[tokio::test]
async fn a_zuis_bot_zuisd_refuses_is_exit_1_and_nothing_is_typed() {
    let s = serve().await;
    s.ready("a").await;
    s.engine.script().submitted.clear();
    for bad in [
        " zed ",
        "zed\n",
        "Not A Name",
        "UPPER",
        "x".repeat(33).as_str(),
        "-dash",
    ] {
        let ran = s.with(&["send", "a", "hi"], &[("ZUIS_BOT", bad)]).await;
        assert_eq!(ran.code, 1, "{bad}: {}", ran.err);
        assert!(ran.err.contains("invalid_request"), "{}", ran.err);
    }
    s.ok(&["create", "b", "--profile", "claude"]).await;
    let started = s.engine.script().specs.len();
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    let ran = s.with(&["start", "b", "hi"], &[("ZUIS_BOT", "BAD")]).await;
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(s.engine.script().submitted.is_empty());
    assert_eq!(
        s.engine.script().specs.len(),
        started,
        "nothing was started"
    );
    assert_eq!(rows_of(&s).await, Vec::new());
    // A start with no message sends no label, so a bad one is not in the way.
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    let ran = s.with(&["start", "b"], &[("ZUIS_BOT", "BAD")]).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
}

#[tokio::test]
async fn logs_against_a_real_server_prints_what_was_sent() {
    let s = serve().await;
    s.ready("a").await;
    s.with(&["send", "a", "line one\nline two"], &[("ZUIS_BOT", "zed")])
        .await;
    s.ok(&["send", "a", "plain"]).await;
    let out = s.ok(&["logs"]).await;
    assert!(
        out.contains("bot:zed") && out.contains("line one⏎line two"),
        "{out}"
    );
    assert!(out.contains("none") && out.contains("plain"), "{out}");
    let only_bots = s.ok(&["logs", "--sender", "bot"]).await;
    assert!(
        only_bots.contains("bot:zed") && !only_bots.contains("plain"),
        "{only_bots}"
    );
    let one = s.ok(&["logs", "-n", "1", "--json"]).await;
    assert_eq!(one.lines().count(), 1);
    assert_eq!(Server::json(&one)["text"], "plain");
    assert!(s.ok(&["logs", "--bot", "nobody"]).await.lines().count() == 1);
}

async fn run(s: &Server, args: &[&str], bot: Option<&str>) -> Ran {
    let env: Vec<(&str, &str)> = bot.map(|b| ("ZUIS_BOT", b)).into_iter().collect();
    s.with(args, &env).await
}

/// A stub with auth on: the token URL is its own, and each token it gives is
/// numbered. `logs` is answered by `reply(number of the logs request)`.
async fn expiring(reply: impl Fn(usize) -> String + Send + 'static) -> (String, Asked) {
    expiring_by(move |n, _| reply(n)).await
}

/// `reply(number of the logs request, its Authorization header)`. A token is
/// valid for one request: a request with the one before is refused.
async fn expiring_by(reply: impl Fn(usize, &str) -> String + Send + 'static) -> (String, Asked) {
    let logs = Arc::new(Mutex::new(0));
    let tokens = Arc::new(Mutex::new(0));
    stub_full(
        |own| {
            format!(
                r#"{{"auth":true,"ways":["token"],"token_url":"{own}/v1/auth/token","oidc":null}}"#
            )
        },
        move |line, auth| {
            Some(if line.starts_with("POST /v1/auth/token") {
                let mut n = tokens.lock().expect("lock");
                *n += 1;
                json!({"access_token": format!("t{n}"), "token_type": "Bearer", "expires_in": 1})
                    .to_string()
            } else {
                let mut n = logs.lock().expect("lock");
                *n += 1;
                reply(*n, auth)
            })
        },
    )
    .await
}

const EXPIRED: &str = r#"!401 {"error":{"code":"unauthenticated","message":"no valid credential","retry_safe":false}}"#;
const CLIENT: [(&str, &str); 2] = [("ZUIS_CLIENT_ID", "ci"), ("ZUIS_CLIENT_SECRET", "s")];

fn tokens_asked(asked: &Asked) -> usize {
    let asked = asked.lock().expect("lock");
    asked
        .iter()
        .filter(|l| l.starts_with("POST /v1/auth/token"))
        .count()
}

#[tokio::test]
async fn follow_gets_a_new_token_when_it_runs_out_and_keeps_printing() {
    let (url, asked) = expiring(|n| match n {
        1 => page("e1", &[entry(1, None, "none", None, "one")], false, 1),
        // The token has run out.
        2 => EXPIRED.to_owned(),
        3 => page("e1", &[entry(2, None, "none", None, "two")], false, 2),
        // And again, later.
        4 => EXPIRED.to_owned(),
        5 => page("e1", &[entry(3, None, "none", None, "three")], false, 3),
        _ => page("e1", &[], false, 3),
    })
    .await;
    let child = common::spawn(&url, &["--json", "logs", "--follow"], &CLIENT);
    let (lines, _) = tokio::task::spawn_blocking(move || follow_lines(child, 3))
        .await
        .expect("join");
    let texts: Vec<String> = lines
        .iter()
        .map(|l| {
            serde_json::from_str::<Value>(l).expect("json")["text"]
                .as_str()
                .expect("t")
                .to_owned()
        })
        .collect();
    assert_eq!(texts, ["one", "two", "three"], "{lines:?}");
    // One token to begin with and one for each time it ran out.
    assert_eq!(tokens_asked(&asked), 3);
}

#[tokio::test]
async fn a_second_refusal_in_a_row_ends_follow_as_before_with_one_new_token() {
    let (url, asked) = expiring(|n| {
        if n == 1 {
            page("e1", &[], false, 0)
        } else {
            EXPIRED.to_owned()
        }
    })
    .await;
    let ran = zuis_env(&url, &["logs", "--follow"], "", &CLIENT).await;
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(ran.err.contains("unauthenticated"), "{}", ran.err);
    assert_eq!(tokens_asked(&asked), 2, "one new token, not a loop");
}

#[tokio::test]
async fn without_follow_a_first_refusal_is_also_tried_once_more() {
    let (url, asked) = expiring(|n| {
        if n == 1 {
            EXPIRED.to_owned()
        } else {
            page("e1", &[entry(1, None, "none", None, "x")], false, 1)
        }
    })
    .await;
    let ran = zuis_env(&url, &["logs"], "", &CLIENT).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(tokens_asked(&asked), 2);
}

#[tokio::test]
async fn the_request_that_is_tried_again_carries_the_new_token() {
    // A token is good for one request. The old one is refused; only the one
    // that was got after it passes.
    let used = Mutex::new(std::collections::HashSet::new());
    let (url, _) = expiring_by(move |n, auth| {
        if !used.lock().expect("lock").insert(auth.trim().to_owned()) {
            return EXPIRED.to_owned();
        }
        page(
            "e1",
            &[entry(n as i64, None, "none", None, &format!("row{n}"))],
            false,
            n as i64,
        )
    })
    .await;
    let child = common::spawn(&url, &["--json", "logs", "--follow"], &CLIENT);
    let (lines, code) = tokio::task::spawn_blocking(move || follow_lines(child, 3))
        .await
        .expect("join");
    assert!(lines.len() >= 3, "{lines:?}");
    // It was still running: only the test ended it.
    assert_ne!(code, Some(1), "{lines:?}");
}

// @proves local.says-so
#[tokio::test]
async fn t45_create_for_a_local_bot_warns_on_standard_error_and_still_creates() {
    let s = serve().await;
    // `local` is the default and says so; the warning is on standard error only.
    let ran = s.run(&["create", "a", "--profile", "claude"]).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(ran.err.contains("the runtime is local"), "{}", ran.err);
    assert!(ran.err.contains("no sandbox"), "{}", ran.err);
    assert!(!ran.out.contains("no sandbox"), "{}", ran.out);
    assert!(ran.out.contains("runtime local"), "{}", ran.out);
    // Named, it is the same.
    let named = s
        .run(&["create", "b", "--profile", "claude", "--runtime", "local"])
        .await;
    assert_eq!(named.code, 0, "{}", named.err);
    assert!(named.err.contains("the runtime is local"), "{}", named.err);
    // The bot is there, with its runtime, and `--json` stays one document.
    let json = s.run(&["ls", "--json"]).await;
    let list = Server::json(&json.out);
    assert_eq!(list["items"][0]["runtime"], "local");
}

#[tokio::test]
async fn t45_a_runtime_that_zuisd_does_not_have_is_refused_with_no_local_warning() {
    let s = serve().await;
    // This zuisd has no docker runtime: 422 runtime_unknown.
    let ran = s
        .run(&["create", "a", "--profile", "claude", "--runtime", "docker"])
        .await;
    assert_ne!(ran.code, 0, "{}", ran.out);
    assert!(ran.err.contains("runtime_unknown"), "{}", ran.err);
    assert!(!ran.err.contains("the runtime is local"), "{}", ran.err);
    assert_eq!(s.ok(&["ls"]).await.lines().count(), 1, "no bot was made");
    // The CLI refuses a runtime of another name before asking zuisd.
    let ran = s
        .run(&["create", "a", "--profile", "claude", "--runtime", "vm"])
        .await;
    assert_ne!(ran.code, 0);
    assert!(ran.err.contains("vm"), "{}", ran.err);
}

#[tokio::test]
async fn t45_ls_shows_runtime_sandbox_and_user() {
    let rows = [
        json!({"name": "a", "runtime": "local", "sandboxed": false,
               "run_as": {"uid": 1000, "same_user": true, "user_namespace": "none"}}),
        json!({"name": "b", "runtime": "docker", "sandboxed": true,
               "run_as": {"uid": 1001, "same_user": false, "user_namespace": "userns-remap"}}),
        json!({"name": "c", "runtime": "docker", "sandboxed": true,
               "run_as": {"uid": null, "same_user": null, "user_namespace": "none"}}),
    ]
    .map(|facts| {
        let mut bot: Value = Server::json(&named("x", "idle", "ready", "/srv/x"));
        for (k, v) in facts.as_object().unwrap() {
            bot[k] = v.clone();
        }
        bot.to_string()
    });
    let page = format!(r#"{{"items":[{}],"next":null}}"#, rows.join(","));
    let (url, _) = stub(move |_| Some(page.clone())).await;
    let ran = zuis(&url, &["ls"], "").await;
    // The columns are two or more spaces apart; a USER value has one inside.
    let rows: Vec<Vec<&str>> = ran
        .out
        .lines()
        .map(|l| {
            l.split("  ")
                .filter(|c| !c.trim().is_empty())
                .map(str::trim)
                .collect()
        })
        .collect();
    let shown: Vec<_> = rows[1..].iter().map(|r| (r[0], r[6], r[7], r[8])).collect();
    assert_eq!(
        shown,
        [
            ("a", "local", "no", "1000 (you)"),
            ("b", "docker", "yes", "1001"),
            ("c", "docker", "yes", "-"),
        ]
    );
}

#[tokio::test]
async fn t45_rm_of_a_bot_that_left_a_volume_names_it_and_a_plain_rm_says_nothing_more() {
    let kept = r#"{"detail":"the volume zuis-box-1 was kept; remove it with `docker volume rm zuis-box-1`","volume":{"name":"zuis-box-1","kept":true},"later":1}"#;
    let (url, _) = stub(move |line| {
        line.starts_with("DELETE /v1/bots/b")
            .then(|| kept.to_owned())
    })
    .await;
    let ran = zuis(&url, &["rm", "b"], "").await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(
        ran.out,
        "removed b; its home is kept\n\
         the volume zuis-box-1 was kept; remove it with `docker volume rm zuis-box-1`\n"
    );
    // With `--json` the answer is printed as zuisd sent it, with the fields this build does not
    // know; and a 204 prints nothing.
    let ran = zuis(&url, &["--json", "rm", "b"], "").await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(ran.out, format!("{kept}\n"));
    let (url, _) = stub(|line| line.starts_with("DELETE ").then(|| "!204 ".to_owned())).await;
    let ran = zuis(&url, &["rm", "a"], "").await;
    assert_eq!(ran.out, "removed a; its home is kept\n");
    let ran = zuis(&url, &["--json", "rm", "a"], "").await;
    assert_eq!((ran.code, ran.out.as_str()), (0, ""), "{}", ran.err);
}

/// The first column of `zuis queue`, under its two heading lines.
fn ids(table: &str) -> Vec<&str> {
    let rows = table.lines().skip(2);
    rows.filter_map(|line| line.split_whitespace().next())
        .collect()
}

#[tokio::test]
async fn the_queue_of_a_bot_through_the_cli() {
    let s = serve_queued().await;
    s.ok(&["create", "a", "--profile", "claude"]).await;
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    s.ok(&["start", "a"]).await;
    s.engine.set(vec![agent(StateHint::Working)]);
    for text in ["one", "two", "three"] {
        let sent = s.ok(&["send", "a", text]).await;
        assert!(sent.starts_with("queued ("), "{sent}");
        assert!(sent.contains("waiting") || sent.contains("place"), "{sent}");
    }

    let list = s.ok(&["queue", "a"]).await;
    assert!(list.starts_with("a: working\n"), "{list}");
    assert_eq!(ids(&list), ["1", "2", "3"]);
    let moved = s.ok(&["queue", "move", "a", "3", "--before", "1"]).await;
    assert_eq!(ids(&moved), ["3", "1", "2"]);
    let moved = s.ok(&["queue", "move", "a", "3"]).await;
    assert_eq!(ids(&moved), ["1", "2", "3"]);

    let logs = s.ok(&["logs"]).await;
    let last = logs.lines().last().expect("a line");
    assert!(last.starts_with("- "), "{logs}");
    assert!(
        last.contains(" queued ") && last.ends_with("three"),
        "{logs}"
    );
    let lines = s.ok(&["logs", "--json"]).await;
    let line: Value = serde_json::from_str(lines.lines().next().expect("a line")).expect("json");
    assert_eq!(line["state"], "queued");
    assert_eq!(line["id"], Value::Null);
    assert_eq!(line["queue_id"], 1);

    assert_eq!(s.ok(&["queue", "rm", "a", "2"]).await, "");
    let gone = s.run(&["queue", "rm", "a", "2"]).await;
    assert_eq!(gone.code, 1);
    assert!(gone.err.contains("queue_item_gone"), "{}", gone.err);
    assert!(gone.err.contains("hint: zuis queue a"), "{}", gone.err);
    assert_eq!(s.run(&["queue", "rm", "a"]).await.code, 2);
    assert_eq!(s.ok(&["queue", "rm", "a", "--all"]).await, "");
    assert_eq!(s.ok(&["queue", "a"]).await, "a: working\nnothing waits\n");
}

#[tokio::test]
async fn follow_prints_a_waiting_message_once_and_then_what_became_of_it() {
    let waiting = json!({
        "queue_id": 7, "bot": "a", "via": "none", "actor": null, "from_bot": null,
        "text": "later", "mode": "queue", "queued_at": "2026-12-25T10:00:00.000000000Z",
        "position": 1, "reason": "working", "waiting_for": null
    });
    let (url, _) = stub(move |line| {
        let after = query_of(line).get("after").cloned();
        let (entries, queued, next) = match after.as_deref() {
            // Waits for two polls, then it has its row.
            None => (vec![], vec![waiting.clone()], 0),
            Some("0") => {
                let mut row = entry(1, None, "none", None, "later");
                row["queue_id"] = json!(7);
                (vec![row], vec![], 1)
            }
            Some(_) => (vec![], vec![waiting.clone()], 1),
        };
        let mut body: Value =
            serde_json::from_str(&page("e1", &entries, false, next)).expect("page");
        body["queued"] = json!(queued);
        Some(body.to_string())
    })
    .await;
    let child = common::spawn(&url, &["--json", "logs", "--follow"], &[]);
    let (lines, _) = tokio::task::spawn_blocking(move || follow_lines(child, 2))
        .await
        .expect("join");
    let told: Vec<(Value, Value)> = lines
        .iter()
        .map(|line| {
            let line: Value = serde_json::from_str(line).expect("json");
            (line["state"].clone(), line["queue_id"].clone())
        })
        .collect();
    let both = [("queued", 7), ("delivered", 7)];
    assert_eq!(told, both.map(|(s, i)| (json!(s), json!(i))), "{lines:?}");
}

#[tokio::test]
async fn an_older_zuisd_is_named_as_the_reason_there_is_no_queue() {
    let (url, _) = stub(|_| {
        let body = r#"{"error":{"code":"not_found","message":"no such route","retry_safe":false}}"#;
        Some(format!("!404 {body}"))
    })
    .await;
    for args in [
        &["queue", "a"][..],
        &["queue", "rm", "a", "1"],
        &["queue", "move", "a", "1"],
    ] {
        let ran = zuis(&url, args, "").await;
        assert_eq!(ran.code, 1, "{args:?}: {}", ran.err);
        assert!(
            ran.err.contains("zuisd 0.8 or newer"),
            "{args:?}: {}",
            ran.err
        );
    }
}

// @ref CLI-1
#[tokio::test]
async fn interrupt_ends_the_turn_and_says_which_bot_asked() {
    let s = serve().await;
    s.ready("a").await;
    s.engine.set(vec![agent(StateHint::Working)]);
    s.engine.forget();
    let ran = s.with(&["interrupt", "a"], &[("ZUIS_BOT", "zed")]).await;
    assert_eq!((ran.code, ran.out.as_str()), (0, ""), "{}", ran.err);
    assert!(s.engine.calls().contains(&"keys".to_owned()));
    let client = zuis_api::Client::new(&s.url).expect("client");
    let audit = client.audit_log(Some(1)).await.expect("audit");
    assert_eq!(
        audit.items[0].action,
        "POST /v1/bots/{name}/interrupt (from zed)"
    );
}

// @ref CLI-1
#[tokio::test]
async fn send_takes_one_mode() {
    let s = serve_queued().await;
    s.ready("a").await;
    for flag in ["--queue", "--steer", "--now"] {
        let ran = s.with(&["send", "a", "hi", flag], &[]).await;
        assert_eq!(ran.code, 0, "{flag}: {}", ran.err);
    }
    let client = zuis_api::Client::new(&s.url).expect("client");
    let audit = client.audit_log(Some(1)).await.expect("audit");
    assert_eq!(audit.items[0].action, "POST /v1/bots/{name}/messages (now)");
    let two = s.with(&["send", "a", "hi", "--now", "--steer"], &[]).await;
    assert_eq!(two.code, 2, "{}", two.err);
}
