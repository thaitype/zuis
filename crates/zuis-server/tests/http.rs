//! The router over real HTTP, with real state file and homes and a fake engine.

#[path = "../../zuis-core/tests/support/mod.rs"]
mod support;

use std::sync::Arc;
use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use support::{FakeEngine, agent, stale_idle};
use zuis_api::{
    Client, ClientError, CreateBot, KeyItem, KeyText, ProfileSource, ResizePane, SendKeys,
    SendOutcome, StartBot, StatusReason, WhileWorking,
};
use zuis_claude::{ClaudeCode, slug};
use zuis_core::terminal::{
    EngineKind, Host, KindTable, StateHint, TerminalAgent, builtin_profiles,
};
use zuis_core::{BotName, Core, ErrorCode};
use zuis_runner_proto::calls::{InterruptReq, SendReq};
use zuis_server::auth::{Auth, start_local};
use zuis_server::home::HomeDirs;
use zuis_server::http::{App, HostRule, Ui, router, status_of};
use zuis_server::logs::Logs;
use zuis_server::registry::{ProfileBase, SqliteRegistry};
use zuis_server::runner::RunnerSends;
use zuis_store::{Db, SqliteDb, Stmt};

struct Server {
    dir: tempfile::TempDir,
    engine: Arc<FakeEngine>,
    app: Arc<App>,
    db: Arc<SqliteDb>,
    /// The lines zuisd would say on its error output about the send log.
    said: Arc<std::sync::Mutex<Vec<String>>>,
    url: String,
    client: Client,
    /// A token of the client `local`, which every call carries.
    token: String,
}

async fn serve() -> Server {
    serve_ui(None).await
}

thread_local! {
    /// Whether the next server of this test has a queue. The other tests send
    /// one message after another and expect each to be typed at once.
    static QUEUE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

async fn serve_queued() -> Server {
    QUEUE.set(true);
    serve().await
}

/// `files` are written to a directory that the UI is then served from.
async fn serve_ui(files: Option<&[(&str, &str)]>) -> Server {
    let dir = tempfile::tempdir().expect("dir");
    serve_in(dir, files).await
}

/// Claude Code's conversations are looked for under `dir`/config.
async fn serve_in(dir: tempfile::TempDir, files: Option<&[(&str, &str)]>) -> Server {
    serve_with(dir, files, None).await
}

/// `public` is `ZUIS_PUBLIC_URL`.
async fn serve_with(
    dir: tempfile::TempDir,
    files: Option<&[(&str, &str)]>,
    public: Option<&str>,
) -> Server {
    serve_all(dir, files, public, 0).await
}

/// `warn_size` is `ZUIS_LOGS_WARN_SIZE`.
async fn serve_all(
    dir: tempfile::TempDir,
    files: Option<&[(&str, &str)]>,
    public: Option<&str>,
    warn_size: u64,
) -> Server {
    serve_full(dir, files, public, warn_size, None).await
}

/// `cap` is `[auth] tries_per_minute` of `config.toml`.
async fn serve_full(
    dir: tempfile::TempDir,
    files: Option<&[(&str, &str)]>,
    public: Option<&str>,
    warn_size: u64,
    cap: Option<usize>,
) -> Server {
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
            &dir.path().join("state"),
            &[EngineKind("fake")],
            base_profiles,
        )
        .await
        .expect("state"),
    );
    let local = start_local(&registry.db(), &dir.path().join("state"))
        .await
        .expect("the client local");
    // Signed here, not asked for, so that no try of the attempts limit is used.
    let claims = zuis_server::auth::jwt::Claims::new("local", 1, now(), "test".into());
    let token = zuis_server::auth::jwt::sign(&local.key, &claims);
    let auth = Auth::on(local.key, registry.db())
        .with_state(dir.path().join("state"))
        .with_tries_per_minute(cap);
    let db = registry.db();
    let said = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let lines = Arc::clone(&said);
    let logs = Arc::new(
        Logs::new(registry.db(), warn_size)
            .with_say(move |line| lines.lock().expect("lines").push(line.to_owned())),
    );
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
        vec![Arc::new(
            TerminalAgent::new(runtimes, kinds)
                .with_settings(registry.clone())
                .with_host(Host {
                    user_home: dir.path().to_owned(),
                    env: vec![(
                        "CLAUDE_CONFIG_DIR".into(),
                        dir.path().join("config").to_str().expect("utf8").into(),
                    )],
                }),
        )],
    )
    .with_send_log(logs.clone())
    .with_settings(registry.clone());
    let core = if QUEUE.get() {
        core.with_queue(Arc::new(zuis_server::queue::Queue::new(registry.db())))
    } else {
        core
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let address = listener.local_addr().expect("address");
    let hosts = HostRule::any();
    let mut app = App::new(core, vec![engine.clone()], hosts, auth, logs)
        .with_public_url(public.map(str::to_owned));
    if let Some(files) = files {
        let ui = dir.path().join("ui");
        for (name, text) in files {
            let path = ui.join(name);
            std::fs::create_dir_all(path.parent().expect("dir")).expect("dir");
            std::fs::write(path, text).expect("file");
        }
        app = app.with_ui(Ui::Dir(ui));
    }
    let app = Arc::new(app);
    // As zuisd does: without it no worker looks at a queue.
    app.start_queue().await.expect("queue");
    let routes = router(Arc::clone(&app));
    tokio::spawn(async move { axum::serve(listener, routes).await });
    let url = format!("http://{address}");
    let client = Client::new(&url).expect("client").with_bearer(&token);
    Server {
        dir,
        engine,
        app,
        db,
        said,
        url,
        client,
        token,
    }
}

impl Server {
    async fn create(&self, name: &str) {
        let bot = CreateBot {
            name: name.into(),
            profile: "claude".into(),
            home: None,
            runtime: None,
        };
        self.client.create(&bot).await.expect("create");
    }

    async fn start(&self, name: &str) {
        self.engine.play([vec![], vec![agent(StateHint::Idle)]]);
        self.client
            .start(
                name,
                &StartBot {
                    resume: false,
                    ..Default::default()
                },
            )
            .await
            .expect("start");
    }

    /// A raw request, for what the client would never send.
    async fn raw(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (StatusCode, Value, reqwest::header::HeaderMap) {
        let http = zuis_api::tls::builder().no_proxy().build().expect("http");
        let mut request = http
            .request(method, format!("{}{path}", self.url))
            .body(body.to_owned());
        // `anonymous` is no header: it says to send no token of ours.
        let own = !headers
            .iter()
            .any(|(n, _)| matches!(*n, "authorization" | "anonymous"));
        if own {
            request = request.bearer_auth(&self.token);
        }
        for (name, value) in headers.iter().filter(|(n, _)| *n != "anonymous") {
            request = request.header(*name, *value);
        }
        let response = request.send().await.expect("response");
        let status = response.status();
        let headers = response.headers().clone();
        let text = response.text().await.expect("text");
        let json = serde_json::from_str(&text).unwrap_or(Value::String(text));
        (status, json, headers)
    }

    async fn post(&self, path: &str, body: &str) -> (StatusCode, String) {
        let json = [("content-type", "application/json")];
        let (status, body, _) = self.raw(Method::POST, path, &json, body).await;
        (status, body["error"]["code"].as_str().unwrap_or("").into())
    }
}

fn api_error<T: std::fmt::Debug>(result: Result<T, ClientError>) -> (u16, String) {
    match result {
        Err(ClientError::Api { status, error, .. }) => (status, error.code),
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn t10_every_code_has_its_status() {
    use ErrorCode as C;
    for (code, status) in [
        (C::InvalidRequest, 400),
        (C::InvalidKey, 400),
        (C::BotNotFound, 404),
        (C::BotExists, 409),
        (C::HomeNotEmpty, 409),
        (C::BotRunning, 409),
        (C::BotNotStarted, 409),
        (C::StaleEpoch, 409),
        (C::StaleRev, 409),
        (C::LogsReset, 409),
        (C::BotMissing, 409),
        (C::BotAmbiguous, 409),
        (C::BotNotRunning, 409),
        (C::BotBlocked, 409),
        (C::NoSession, 409),
        (C::BotNotReady, 409),
        (C::BotWorking, 409),
        (C::RuntimeGone, 409),
        (C::MessageTooLarge, 413),
        (C::ProfileUnknown, 422),
        (C::ProfileUnknownKind, 422),
        (C::RuntimeUnknown, 422),
        (C::Unsupported, 422),
        (C::TranscriptUnreadable, 422),
        (C::BotBusy, 429),
        (C::TooManyAttempts, 429),
        (C::Unauthenticated, 401),
        (C::InvalidClient, 401),
        (C::SetupNeeded, 401),
        (C::CsrfFailed, 403),
        (C::SetupCodeInvalid, 400),
        (C::SetupDone, 409),
        (C::HomeNotAllowed, 409),
        (C::EngineFailed, 502),
        (C::StartFailed, 502),
        (C::ContinueFailed, 502),
        (C::EngineUnavailable, 503),
        (C::RuntimeUnavailable, 503),
        (C::StartTimeout, 504),
        (C::Internal, 500),
    ] {
        assert_eq!(status_of(code).as_u16(), status, "{}", code.as_str());
    }
}

#[tokio::test]
async fn t10_with_auth_on_every_host_is_served_and_the_credential_decides() {
    let s = serve().await;
    let port = s.url.rsplit(':').next().expect("port").to_owned();
    for host in [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("evil.example:{port}"),
        format!("127.0.0.1.evil.example:{port}"),
        format!("192.168.1.5:{port}"),
        "127.0.0.1:1".to_owned(),
        "127.0.0.1".to_owned(),
        "zuis.example.com".to_owned(),
    ] {
        // Public, and with no credential.
        let (status, body, _) = s
            .raw(Method::GET, "/v1/health", &[("host", &host), ANON], "")
            .await;
        assert_eq!(status, StatusCode::OK, "{host}");
        assert_eq!(body, json!({"status": "ok"}), "{host}");
        // Not public: no credential is 401 (never forbidden_host), a token is 200.
        let (status, body, _) = s
            .raw(Method::GET, "/v1/bots", &[("host", &host), ANON], "")
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{host}");
        assert_ne!(body["error"]["code"], "forbidden_host", "{host}");
        let bearer = format!("Bearer {}", s.token);
        let (status, _, _) = s
            .raw(
                Method::GET,
                "/v1/health/engines",
                &[("host", &host), ("authorization", &bearer)],
                "",
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{host}");
    }
}

/// The token a runner proves itself with opens nothing of the API.
// @proves node-socket.credentials-apart
#[tokio::test]
async fn a_token_of_a_runner_is_refused_on_the_api() {
    use zuis_core::RunnerTokens;
    let s = serve().await;
    s.create("alice").await;
    let tokens = zuis_server::tokens::RunnerTokenStore::new(s.db.clone());
    let token = tokens
        .issue(&zuis_core::BotName::new("alice").expect("name"))
        .await
        .expect("token");
    let bearer = format!("Bearer {}", token.expose());
    for (method, path) in [
        (Method::GET, "/v1/bots"),
        (Method::GET, "/v1/bots/alice"),
        (Method::GET, "/v1/health/engines"),
        (Method::GET, "/v1/logs"),
    ] {
        let (status, _, _) = s.raw(method, path, &[("authorization", &bearer)], "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    // The same call with the client's own token is let in.
    let own = format!("Bearer {}", s.token);
    let (status, _, _) = s
        .raw(Method::GET, "/v1/bots", &[("authorization", &own)], "")
        .await;
    assert_eq!(status, StatusCode::OK);
}

// @proves send-socket.bad-recipient
#[tokio::test]
async fn a_send_of_a_runner_to_a_name_that_is_not_one_is_refused() {
    let s = serve().await;
    for name in ["alice", "bob"] {
        s.create(name).await;
        s.start(name).await;
    }
    let from = BotName::new("alice").expect("name");
    let send = |to: &str| {
        let request = SendReq {
            to: to.into(),
            text: "hello".into(),
            mode: None,
        };
        RunnerSends::send(&*s.app, &from, request)
    };
    for to in ["..", "A", "a/b"] {
        let answer = send(to).await;
        assert_eq!(answer.status, 400, "{to}: {}", answer.body);
        assert_eq!(answer.body["error"]["code"], "invalid_request", "{to}");
        assert!(s.engine.script().submitted.is_empty(), "{to} was typed");
        assert_eq!(s.logs("").await["entries"], json!([]), "{to} has a row");
    }
    // A good name is sent, so the refusals above are about the name.
    let answer = send("bob").await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(s.engine.script().submitted.len(), 1);
    assert_eq!(s.logs("").await["entries"].as_array().expect("e").len(), 1);
}

#[test]
fn t10_the_host_rule_with_auth_off_is_loopback_on_the_served_port() {
    let off = HostRule::loopback(7420);
    for (host, served) in [
        ("localhost:7420", true),
        ("LOCALHOST:7420", true),
        ("127.0.0.1:7420", true),
        ("127.0.0.2:7420", true),
        ("[::1]:7420", true),
        ("localhost:7421", false),
        ("localhost", false),
        ("127.0.0.1:80", false),
        ("evil.example:7420", false),
        ("127.0.0.1.evil.example:7420", false),
        ("192.168.1.5:7420", false),
        ("0.0.0.0:7420", false),
        ("[fe80::1]:7420", false),
        ("", false),
    ] {
        assert_eq!(off.allows(host), served, "{host:?}");
    }
    // The default port of http is the served one.
    assert!(HostRule::loopback(80).allows("localhost"));
    let on = HostRule::any();
    for host in ["evil.example", "192.168.1.5:7420", "localhost:1", ""] {
        assert!(on.allows(host), "{host:?}");
    }
}

#[tokio::test]
async fn t10_public_health_says_ok_and_nothing_else_to_anyone() {
    let s = serve().await;
    for headers in [
        vec![ANON],
        vec![ANON, ("authorization", "Bearer nope")],
        vec![("authorization", "Bearer nope")],
    ] {
        let (status, body, answer) = s.raw(Method::GET, "/v1/health", &headers, "").await;
        assert_eq!(status, StatusCode::OK, "{headers:?}");
        assert_eq!(body, json!({"status": "ok"}), "exactly this, no version");
        assert!(answer.get("www-authenticate").is_none());
    }
    // The route is no write route, and answers nothing to others.
    let (status, _, _) = s.raw(Method::POST, "/v1/health", &[ANON, JSON], "{}").await;
    assert_ne!(status, StatusCode::OK);
}

#[tokio::test]
async fn t10_the_engines_need_a_credential_and_say_the_version_and_each_engine() {
    let s = serve().await;
    let (status, body, _) = s.raw(Method::GET, "/v1/health/engines", &[ANON], "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(
        body.get("version").is_none() && body.get("engines").is_none(),
        "{body}"
    );
    let (status, _, _) = s
        .raw(
            Method::GET,
            "/v1/health/engines",
            &[("authorization", "Bearer nope")],
            "",
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let health = s.client.health().await.expect("health");
    assert_eq!(health.version, env!("CARGO_PKG_VERSION"));
    assert!(health.engines[0].available);
    assert_eq!(s.client.alive().await.expect("alive").status, "ok");
}

#[tokio::test]
async fn t10_a_post_needs_json_and_nothing_allows_other_sites() {
    let s = serve().await;
    s.create("a").await;
    s.start("a").await;
    s.engine.forget();
    for path in ["/v1/bots/a/stop", "/v1/bots/a/messages", "/v1/bots"] {
        for headers in [
            vec![],
            vec![("content-type", "text/plain")],
            vec![("content-type", "application/x-www-form-urlencoded")],
        ] {
            let (status, body, _) = s
                .raw(Method::POST, path, &headers, "{\"text\":\"x\"}")
                .await;
            assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{path}");
            assert_eq!(body["error"]["code"], "unsupported_media_type");
        }
    }
    assert!(s.engine.calls().is_empty(), "nothing ran");

    let origin = [
        ("origin", "http://evil.example"),
        ("access-control-request-method", "DELETE"),
    ];
    let (status, _, headers) = s.raw(Method::OPTIONS, "/v1/bots/a", &origin, "").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(
        !headers
            .keys()
            .any(|k| k.as_str().starts_with("access-control"))
    );
}

#[tokio::test]
async fn t10_bad_requests_get_the_error_envelope() {
    let s = serve().await;
    for (path, body) in [
        ("/v1/bots", "{"),
        ("/v1/bots", r#"{"name":"a"}"#),
        (
            "/v1/bots",
            r#"{"name":"a","profile":"claude","pane_id":"w1:p1"}"#,
        ),
        ("/v1/bots", r#"{"name":"A","profile":"claude"}"#),
        ("/v1/bots/a/start", r#"{"session_id":"x"}"#),
    ] {
        let answer = s.post(path, body).await;
        assert_eq!(
            answer,
            (StatusCode::BAD_REQUEST, "invalid_request".into()),
            "{body}"
        );
    }
    let huge = format!(r#"{{"text":"{}"}}"#, "x".repeat(5 * 1024 * 1024));
    let answer = s.post("/v1/bots/a/messages", &huge).await;
    assert_eq!(
        answer,
        (StatusCode::PAYLOAD_TOO_LARGE, "message_too_large".into())
    );
    let answer = s.post("/v1/nothing", "{}").await;
    assert_eq!(answer, (StatusCode::NOT_FOUND, "not_found".into()));
    let (status, body, _) = s.raw(Method::PUT, "/v1/bots", &[], "").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["error"]["code"], "method_not_allowed");
    let (status, body, _) = s.raw(Method::GET, "/v1/bots/%FF", &[], "").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body, _) = s.raw(Method::GET, "/v1/bots?limit=x", &[], "").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    assert_eq!(
        api_error(s.client.bot("ghost").await),
        (404, "bot_not_found".into())
    );
}

#[tokio::test]
async fn t10_a_bot_from_create_to_remove() {
    let s = serve().await;
    let health = s.client.health().await.expect("health");
    assert!(health.engines[0].available);
    let json = [("content-type", "application/json; charset=utf-8")];
    let body = r#"{"name":"a","profile":"claude"}"#;
    let (status, created, _) = s.raw(Method::POST, "/v1/bots", &json, body).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["status"], "created");
    assert_eq!(created["reason"], "created");
    assert_eq!(created["agent"]["expect_process"], "claude");
    assert_eq!(created["provider"], "terminal");
    assert_eq!(created["kind"], "claude-code");
    assert!(created["agent"].get("kind").is_none());
    assert!(created["agent"].get("agent_session").is_none());
    // Said, as null, before anything happened.
    assert!(created["last_active_at"].is_null() && created.get("last_active_at").is_some());
    // `hostname` is on Linux and macOS alike.
    let host = std::process::Command::new("hostname")
        .output()
        .expect("hostname");
    assert_eq!(
        created["machine"],
        String::from_utf8_lossy(&host.stdout).trim()
    );

    s.start("a").await;
    let bot = s.client.bot("a").await.expect("get");
    assert_eq!((bot.reason, bot.epoch), (StatusReason::Ready, 1));
    assert_eq!(bot.status, zuis_api::BotStatus::Idle);
    assert!(bot.created_at.ends_with('Z'));
    assert!(
        bot.last_active_at
            .as_deref()
            .is_some_and(|at| at.ends_with('Z'))
    );
    let sent = s.client.send("a", "hi\x1b").await.expect("send");
    assert_eq!(
        (sent.outcome, sent.bytes, sent.removed_chars),
        (SendOutcome::Delivered, 2, 1)
    );
    let screen = s.client.screen("a", 10).await.expect("screen");
    assert_eq!((screen.text.as_str(), screen.epoch), ("screen", 1));

    s.engine.set(vec![stale_idle()]);
    let failed = s.client.send("a", "x").await;
    let Err(ClientError::Api { status, error, .. }) = failed else {
        panic!("{failed:?}");
    };
    assert_eq!(
        (status, error.code.as_str(), error.retry_safe),
        (409, "bot_not_running", true)
    );

    s.engine.set(vec![agent(StateHint::Idle)]);
    let refused = api_error(s.client.remove("a", false).await);
    assert_eq!(refused, (409, "bot_running".into()));
    s.engine.set(vec![stale_idle()]);
    let stopped = s.client.stop("a").await.expect("stop");
    assert_eq!(
        (stopped.reason, stopped.detail),
        (StatusReason::Stopped, None)
    );
    s.engine.set(vec![]);
    s.client.remove("a", false).await.expect("remove");
    assert!(s.dir.path().join("bots/a").is_dir());
    assert!(
        s.client
            .bots(None, None, None)
            .await
            .expect("list")
            .items
            .is_empty()
    );
}

#[tokio::test]
async fn t15_the_list_pages_over_http() {
    let s = serve().await;
    for i in 0..120 {
        s.create(&format!("b{i:03}")).await;
    }
    let mut after = None;
    let mut sizes = Vec::new();
    loop {
        let page = s
            .client
            .bots(None, after.as_deref(), Some(500))
            .await
            .expect("page");
        sizes.push(page.items.len());
        assert!(sizes.len() <= 3, "the cursor does not move on");
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(sizes, [50, 50, 20]);
    let few = s
        .client
        .bots(Some("b11"), None, Some(3))
        .await
        .expect("page");
    let names: Vec<_> = few.items.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["b110", "b111", "b112"]);
    assert_eq!(few.next.as_deref(), Some("b112"));
}

#[tokio::test]
async fn t19_bad_keys_are_refused_over_http() {
    let s = serve().await;
    s.create("a").await;
    s.start("a").await;
    s.engine.set(vec![agent(StateHint::Blocked)]);
    s.engine.forget();
    let keys = |keys: Vec<KeyItem>, epoch| SendKeys { keys, epoch };
    for (request, expected) in [
        (keys(vec!["F13".into()], None), (400, "invalid_key")),
        (keys(vec!["C-z".into()], None), (409, "key_not_allowed")),
        (keys(vec!["\u{3}".into()], None), (400, "invalid_key")),
        (
            keys(vec!["Enter".into(); 65], None),
            (400, "invalid_request"),
        ),
        (keys(vec![], None), (400, "invalid_request")),
        (keys(vec!["Enter".into()], Some(0)), (409, "stale_epoch")),
    ] {
        let (status, code) = api_error(s.client.keys("a", &request).await);
        assert_eq!((status, code.as_str()), expected);
    }
    assert!(s.engine.writes().is_empty());
    s.client
        .keys("a", &keys(vec!["Down".into(), "Enter".into()], Some(1)))
        .await
        .expect("keys");
    assert_eq!(s.engine.writes(), ["keys"]);
    let typed = |text: &str| KeyItem::Text(KeyText { text: text.into() });
    let bad = keys(vec![typed("a\nb")], None);
    assert_eq!(
        api_error(s.client.keys("a", &bad).await),
        (400, "invalid_key".to_owned())
    );
    let mixed = keys(vec![typed("สวัสดี"), "Home".into()], None);
    s.client.keys("a", &mixed).await.expect("text and a key");
    assert_eq!(s.engine.writes(), ["keys", "keys"]);
}

#[tokio::test]
async fn t19_resize_over_http() {
    let s = serve().await;
    s.create("a").await;
    let size = ResizePane {
        cols: 100,
        rows: 30,
    };
    assert_eq!(
        api_error(s.client.resize("a", &size).await),
        (409, "bot_not_running".to_owned())
    );
    s.start("a").await;
    s.engine.set(vec![agent(StateHint::Idle)]);
    s.engine.forget();
    let wide = ResizePane { cols: 301, ..size };
    assert_eq!(
        api_error(s.client.resize("a", &wide).await),
        (400, "invalid_request".to_owned())
    );
    s.client.resize("a", &size).await.expect("resize");
    assert_eq!(s.engine.writes(), ["resize 100x30"]);
}

#[tokio::test]
async fn t21_profiles_never_show_a_command() {
    let s = serve().await;
    let (_, body, _) = s.raw(Method::GET, "/v1/profiles", &[], "").await;
    assert_eq!(
        body,
        json!({ "items": [
            { "name": "claude", "kind": "claude-code", "description": "Claude Code",
              "model": null, "permission_mode": "manual", "while_working": "queue", "source": "builtin" },
        ]})
    );
}

#[tokio::test]
async fn t18_a_start_goes_on_when_the_client_leaves() {
    let s = serve().await;
    s.create("a").await;
    // Not ready for about a second.
    let mut finds = vec![vec![]];
    finds.extend(std::iter::repeat_n(vec![agent(StateHint::Unknown)], 10));
    finds.push(vec![agent(StateHint::Idle)]);
    s.engine.play(finds);

    let impatient = zuis_api::tls::builder()
        .no_proxy()
        .timeout(Duration::from_millis(200))
        .build()
        .expect("http");
    let gone = impatient
        .post(format!("{}/v1/bots/a/start", s.url))
        .bearer_auth(&s.token)
        .header("content-type", "application/json")
        .body("{}")
        .send()
        .await;
    assert!(gone.expect_err("gave up").is_timeout());
    assert!(
        !s.app.drain(Duration::from_millis(1)).await,
        "still running"
    );
    assert!(s.app.drain(Duration::from_secs(10)).await);

    let db = SqliteDb::open(&s.dir.path().join("state/zuis.db")).expect("db");
    let row = Stmt::new("SELECT lifecycle, epoch, agent_session FROM bots");
    let rows = db.query(row).await.expect("query");
    assert_eq!(rows[0].text("lifecycle").expect("lifecycle"), "started");
    assert_eq!(rows[0].int("epoch").expect("epoch"), 1);
    assert!(rows[0].text("agent_session").is_ok());
}

#[tokio::test]
async fn a_start_takes_a_message_and_a_session() {
    let s = serve().await;
    s.create("a").await;
    for (body, expected) in [
        (
            r#"{"continue":true,"session":"0aa35928-0c6e-4b3b-b033-d066bf6c28ce"}"#,
            (StatusCode::BAD_REQUEST, "invalid_request"),
        ),
        (
            r#"{"session":"latest"}"#,
            (StatusCode::BAD_REQUEST, "invalid_request"),
        ),
        (
            r#"{"session":"0aa35928-0c6e-4b3b-b033-d066bf6c28ce"}"#,
            (StatusCode::CONFLICT, "session_not_found"),
        ),
    ] {
        let (status, code) = s.post("/v1/bots/a/start", body).await;
        assert_eq!((status, code.as_str()), expected, "{body}");
    }
    s.engine.play([vec![], vec![agent(StateHint::Blocked)]]);
    let how = StartBot {
        message: Some("task".into()),
        ..StartBot::default()
    };
    let bot = s.client.start("a", &how).await.expect("started");
    assert_eq!(bot.epoch, 1);
    assert_eq!(bot.not_sent.expect("not sent").code, "bot_blocked");
    assert!(bot.sent.is_none());

    s.create("b").await;
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    let bot = s.client.start("b", &how).await.expect("started");
    assert_eq!(bot.sent.expect("sent").outcome, SendOutcome::Delivered);
    assert!(bot.not_sent.is_none());
}

#[tokio::test]
async fn a_bot_says_which_session_it_would_continue() {
    let s = serve().await;
    s.create("a").await;
    let bot = s.client.bot("a").await.expect("get");
    assert_eq!(bot.agent_session, None);
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    let started = s.client.start("a", &StartBot::default()).await;
    let id = started.expect("start").agent_session.expect("a session");
    let db = SqliteDb::open(&s.dir.path().join("state/zuis.db")).expect("db");
    let row = Stmt::new("SELECT agent_session FROM bots");
    let rows = db.query(row).await.expect("query");
    assert_eq!(rows[0].text("agent_session").expect("stored"), id);
    let list = s.client.bots(None, None, None).await.expect("list");
    assert_eq!(list.items[0].agent_session.as_deref(), Some(id.as_str()));
}

#[tokio::test]
async fn profiles_are_made_and_removed_over_http() {
    let s = serve().await;
    let made = s
        .post(
            "/v1/profiles",
            r#"{"name":"mine","kind":"claude-code","command":"X=zz-secret claude"}"#,
        )
        .await;
    assert_eq!(made.0, StatusCode::CREATED, "{}", made.1);
    for (body, expected) in [
        (
            r#"{"name":"mine","kind":"claude-code","command":"claude"}"#,
            (StatusCode::CONFLICT, "profile_exists"),
        ),
        (
            r#"{"name":"Nope","kind":"claude-code","command":"claude"}"#,
            (StatusCode::BAD_REQUEST, "invalid_request"),
        ),
        (
            r#"{"name":"b","kind":"nope","command":"claude"}"#,
            (StatusCode::UNPROCESSABLE_ENTITY, "profile_unknown_kind"),
        ),
        (
            r#"{"name":"b","kind":"claude-code","command":"claude","extra":1}"#,
            (StatusCode::BAD_REQUEST, "invalid_request"),
        ),
        (
            r#"{"name":"b","kind":"claude-code","command":"claude","while_working":"now"}"#,
            (StatusCode::BAD_REQUEST, "invalid_request"),
        ),
    ] {
        let (status, code) = s.post("/v1/profiles", body).await;
        assert_eq!((status, code.as_str()), expected, "{body}");
    }
    let list = reqwest::get(format!("{}/v1/profiles", s.url))
        .await
        .expect("list")
        .text()
        .await
        .expect("body");
    assert!(!list.contains("zz-secret"), "{list}");
    let list = s.client.profiles().await.expect("list");
    let mine = list.items.iter().find(|p| p.name == "mine").expect("mine");
    assert_eq!(mine.source, ProfileSource::Stored);
    assert_eq!(mine.while_working, WhileWorking::Queue);
    let steers =
        r#"{"name":"two","kind":"claude-code","command":"claude","while_working":"steer"}"#;
    let (status, _) = s.post("/v1/profiles", steers).await;
    assert_eq!(status, StatusCode::CREATED);
    let list = s.client.profiles().await.expect("list");
    let two = list.items.iter().find(|p| p.name == "two").expect("two");
    assert_eq!(two.while_working, WhileWorking::Steer);
    s.client.remove_profile("two").await.expect("removed");

    let bot = CreateBot {
        name: "a".into(),
        profile: "mine".into(),
        home: None,
        runtime: None,
    };
    s.client.create(&bot).await.expect("a bot of it");
    let code = |failed: Result<(), ClientError>| match failed {
        Err(ClientError::Api { status, error, .. }) => (status, error.code),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        code(s.client.remove_profile("mine").await),
        (409, "profile_in_use".into())
    );
    assert_eq!(
        code(s.client.remove_profile("claude").await),
        (409, "profile_read_only".into())
    );
    assert_eq!(
        code(s.client.remove_profile("none").await),
        (404, "profile_not_found".into())
    );
    s.client.remove("a", false).await.expect("rm");
    s.client.remove_profile("mine").await.expect("removed");
    assert_eq!(s.client.profiles().await.expect("list").items.len(), 1);
}

impl Server {
    /// A `PUT` of JSON: the status and the body.
    async fn put(&self, path: &str, body: &str) -> (StatusCode, Value) {
        let json = [("content-type", "application/json")];
        let (status, body, _) = self.raw(Method::PUT, path, &json, body).await;
        (status, body)
    }

    /// The row of a stored profile, as the database has it.
    async fn stored_profile(&self, name: &str) -> zuis_store::Row {
        let db = SqliteDb::open(&self.dir.path().join("state/zuis.db")).expect("db");
        let row = Stmt::new("SELECT * FROM profiles WHERE name = ?").bind(name);
        db.query(row).await.expect("query").remove(0)
    }
}

#[tokio::test]
async fn a_stored_profile_is_edited_and_keeps_its_command() {
    let s = serve().await;
    let full = r#"{"name":"mine","kind":"claude-code","command":"X=1 claude",
        "description":"Work","model":"sonnet","permission_mode":"plan","while_working":"steer"}"#;
    assert_eq!(s.post("/v1/profiles", full).await.0, StatusCode::CREATED);
    for name in ["b", "a"] {
        let bot = CreateBot {
            name: name.into(),
            profile: "mine".into(),
            home: None,
            runtime: None,
        };
        s.client.create(&bot).await.expect("a bot of it");
    }
    s.create("other").await;

    // What is left out is emptied, but the command stays.
    let (status, body) = s
        .put(
            "/v1/profiles/mine",
            r#"{"name":"mine","kind":"claude-code","model":"opus"}"#,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({
            "profile": { "name": "mine", "kind": "claude-code", "description": null,
                "model": "opus", "permission_mode": "manual", "while_working": "queue", "source": "stored" },
            "bots": ["a", "b"],
        })
    );
    let row = s.stored_profile("mine").await;
    assert_eq!(row.text("command").expect("command"), "X=1 claude");
    assert_eq!(row.opt_text("description").expect("description"), None);
    assert_eq!(
        row.opt_text("permission_mode").expect("mode"),
        None,
        "left out"
    );
    assert_eq!(row.text("while_working").expect("mode"), "queue");

    let (status, body) = s
        .put(
            "/v1/profiles/mine",
            r#"{"command":"claude --two","while_working":"steer"}"#,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["profile"]["while_working"], "steer");
    let row = s.stored_profile("mine").await;
    assert_eq!(row.text("command").expect("command"), "claude --two");

    // Refused, and nothing changes.
    for (path, body, expected) in [
        ("/v1/profiles/claude", "{}", (409, "profile_read_only")),
        ("/v1/profiles/none", "{}", (404, "profile_not_found")),
        (
            "/v1/profiles/mine",
            r#"{"name":"yours"}"#,
            (400, "invalid_request"),
        ),
        (
            "/v1/profiles/mine",
            r#"{"kind":"grok"}"#,
            (400, "invalid_request"),
        ),
        (
            "/v1/profiles/mine",
            r#"{"command":""}"#,
            (400, "invalid_request"),
        ),
        (
            "/v1/profiles/mine",
            r#"{"while_working":"now"}"#,
            (400, "invalid_request"),
        ),
        (
            "/v1/profiles/mine",
            r#"{"copy_command_from":"claude"}"#,
            (400, "invalid_request"),
        ),
    ] {
        let (status, answer) = s.put(path, body).await;
        let code = answer["error"]["code"].as_str().unwrap_or("");
        assert_eq!((status.as_u16(), code), expected, "{path} {body}");
    }
    let row = s.stored_profile("mine").await;
    assert_eq!(row.text("command").expect("command"), "claude --two");
    assert_eq!(row.text("while_working").expect("mode"), "steer");
}

/// An edit replaces the profile, so what a client reads has to hold all that it
/// must send back.
#[tokio::test]
async fn an_edit_with_what_was_read_keeps_the_permission_mode() {
    let s = serve().await;
    let made =
        r#"{"name":"mine","kind":"claude-code","command":"claude","permission_mode":"plan"}"#;
    assert_eq!(s.post("/v1/profiles", made).await.0, StatusCode::CREATED);
    let (_, list, _) = s.raw(Method::GET, "/v1/profiles", &[], "").await;
    let items = list["items"].as_array().expect("items");
    let mut read = items
        .iter()
        .find(|p| p["name"] == "mine")
        .expect("mine")
        .clone();
    assert_eq!(read["permission_mode"], "plan");
    read.as_object_mut().expect("object").remove("source");
    read["model"] = json!("opus");
    let (status, body) = s.put("/v1/profiles/mine", &read.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["profile"]["permission_mode"], "plan");
    let row = s.stored_profile("mine").await;
    let mode = row.opt_text("permission_mode").expect("mode");
    assert_eq!(mode, Some("plan"));
}

#[tokio::test]
async fn a_new_profile_takes_the_command_of_another() {
    let s = serve().await;
    let source = r#"{"name":"mine","kind":"claude-code","command":"X=~/w claude"}"#;
    assert_eq!(s.post("/v1/profiles", source).await.0, StatusCode::CREATED);
    for (name, from, command) in [
        ("two", "mine", "X=~/w claude"),
        ("three", "claude", "claude"),
    ] {
        let copy =
            format!(r#"{{"name":"{name}","kind":"claude-code","copy_command_from":"{from}"}}"#);
        let (status, code) = s.post("/v1/profiles", &copy).await;
        assert_eq!(status, StatusCode::CREATED, "{code}");
        let row = s.stored_profile(name).await;
        assert_eq!(row.text("command").expect("command"), command, "as written");
    }
    for (body, expected) in [
        (
            r#"{"name":"b","kind":"claude-code","command":"claude","copy_command_from":"mine"}"#,
            (400, "invalid_request"),
        ),
        (
            r#"{"name":"b","kind":"claude-code"}"#,
            (400, "invalid_request"),
        ),
        (
            r#"{"name":"b","kind":"grok","copy_command_from":"mine"}"#,
            (400, "invalid_request"),
        ),
        (
            r#"{"name":"b","kind":"claude-code","copy_command_from":"none"}"#,
            (404, "profile_not_found"),
        ),
    ] {
        let (status, code) = s.post("/v1/profiles", body).await;
        assert_eq!((status.as_u16(), code.as_str()), expected, "{body}");
    }
}

#[tokio::test]
async fn settings_are_read_and_replaced_and_a_change_is_audited() {
    let s = serve().await;
    let read = || async { s.raw(Method::GET, "/v1/settings", &[], "").await.1 };
    assert_eq!(
        read().await,
        json!({ "auto_trust": false }),
        "off by default"
    );
    let (status, body) = s.put("/v1/settings", r#"{"auto_trust":true}"#).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "auto_trust": true }));
    assert_eq!(read().await, json!({ "auto_trust": true }));
    for body in [
        "{}",
        r#"{"auto_trust":false,"autotrust":false}"#,
        r#"{"auto_trust":"no"}"#,
    ] {
        let (status, answer) = s.put("/v1/settings", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(answer["error"]["code"], "invalid_request", "{body}");
    }
    assert_eq!(read().await, json!({ "auto_trust": true }), "unchanged");
    let (_, log, _) = s.raw(Method::GET, "/v1/auth/log", &[], "").await;
    let rows = log["items"].as_array().expect("rows");
    assert!(
        rows.iter()
            .any(|r| r["action"] == "PUT /v1/settings" && r["outcome"] == "ok"),
        "{log}"
    );
}

/// The trust entries zuis wrote in a `.claude.json`.
fn trusted(file: &std::path::Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    let json: Value = serde_json::from_str(&text).expect("json");
    let projects = json["projects"].as_object().expect("projects");
    projects
        .iter()
        .filter(|(_, entry)| entry["hasTrustDialogAccepted"] == true)
        .map(|(home, _)| home.clone())
        .collect()
}

// @ref SERVER-11, Auto trust. Every folder here is the test's own: the
// server's user home and its `CLAUDE_CONFIG_DIR` are in `s.dir`.
#[tokio::test]
async fn a_start_records_the_trust_of_the_home_only_with_auto_trust_on() {
    let s = serve().await;
    let file = s.dir.path().join("config/.claude.json");
    s.create("off").await;
    s.start("off").await;
    assert!(!file.exists(), "off by default");

    let on = r#"{"auto_trust":true}"#;
    assert_eq!(s.put("/v1/settings", on).await.0, StatusCode::OK);
    s.create("on").await;
    s.start("on").await;
    let home = s.client.bot("on").await.expect("bot").home;
    let home = std::fs::canonicalize(home).expect("home");
    assert_eq!(trusted(&file), [home.to_str().expect("utf8")]);

    // A profile with a config directory of its own gets it there.
    let own = r#"{"name":"own","kind":"claude-code","command":"CLAUDE_CONFIG_DIR=~/own claude"}"#;
    assert_eq!(s.post("/v1/profiles", own).await.0, StatusCode::CREATED);
    let bot = CreateBot {
        name: "third".into(),
        profile: "own".into(),
        home: None,
        runtime: None,
    };
    s.client.create(&bot).await.expect("create");
    s.start("third").await;
    assert_eq!(trusted(&s.dir.path().join("own/.claude.json")).len(), 1);
    assert_eq!(trusted(&file).len(), 1, "not in the other one");

    // A file that cannot be taken as it is stays, and the bot starts.
    std::fs::write(&file, "not json").expect("write");
    s.create("fourth").await;
    s.start("fourth").await;
    assert_eq!(std::fs::read_to_string(&file).expect("read"), "not json");
}

/// The UI is served next to the API and takes none of its paths.
#[tokio::test]
async fn t20_the_web_ui_from_a_directory() {
    let files = [("index.html", "<p>page</p>"), ("assets/a-1.js", "1")];
    let server = serve_ui(Some(&files)).await;
    std::fs::write(server.dir.path().join("secret"), "secret").expect("secret");
    let address = server.url.strip_prefix("http://").expect("url");

    let http = zuis_api::tls::client();
    let get = |path: &str| http.get(format!("http://{address}{path}")).send();
    for page in ["/", "/bots/a.b", "/profiles"] {
        let answer = get(page).await.expect("page");
        assert_eq!(answer.status(), StatusCode::OK, "{page}");
        assert_eq!(answer.headers()["content-type"], "text/html; charset=utf-8");
        assert_eq!(
            answer.headers()["content-security-policy"],
            "frame-ancestors 'none'"
        );
        assert_eq!(answer.headers()["cache-control"], "no-cache");
        assert_eq!(answer.text().await.expect("text"), "<p>page</p>");
    }
    let asset = get("/assets/a-1.js").await.expect("asset");
    assert!(
        asset.headers()["content-type"]
            .to_str()
            .expect("type")
            .starts_with("text/javascript")
    );
    let missing = get("/assets/gone.js").await.expect("missing");
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let anonymous = get("/v1/nothing").await.expect("api");
    assert_eq!(
        anonymous.status(),
        StatusCode::UNAUTHORIZED,
        "the API is not the UI"
    );
    let api = http
        .get(format!("http://{address}/v1/nothing"))
        .bearer_auth(&server.token)
        .send()
        .await
        .expect("api");
    assert_eq!(api.status(), StatusCode::NOT_FOUND);
    assert!(api.text().await.expect("text").contains("not_found"));

    let foreign = http
        .get(format!("http://{address}/"))
        .header("host", "evil.example")
        .send()
        .await
        .expect("foreign");
    // With auth on every Host is served; the page holds nothing a name could steal.
    assert_eq!(foreign.status(), StatusCode::OK);

    // A client would tidy the dots away, so the request is written by hand.
    let mut socket = tokio::net::TcpStream::connect(address)
        .await
        .expect("connect");
    let request =
        format!("GET /../secret HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n\r\n");
    tokio::io::AsyncWriteExt::write_all(&mut socket, request.as_bytes())
        .await
        .expect("write");
    let mut answer = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut socket, &mut answer)
        .await
        .expect("read");
    assert!(!answer.ends_with("secret"), "{answer}");
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn listen(server: &Server, bot: &str, origin: Option<&str>) -> Result<Socket, u16> {
    use tokio_tungstenite::tungstenite::{Error, client::IntoClientRequest};
    let url = format!("{}/v1/bots/{bot}/events", server.url.replace("http", "ws"));
    let mut request = url.into_client_request().expect("request");
    let bearer = format!("Bearer {}", server.token);
    request
        .headers_mut()
        .insert("authorization", bearer.parse().expect("header"));
    if let Some(origin) = origin {
        let value = origin.parse().expect("origin");
        request.headers_mut().insert("origin", value);
    }
    match tokio_tungstenite::connect_async(request).await {
        Ok((socket, _)) => Ok(socket),
        Err(Error::Http(answer)) => Err(answer.status().as_u16()),
        Err(e) => panic!("{e}"),
    }
}

/// The next message, or `None` when nothing comes for three samples.
async fn heard(socket: &mut Socket) -> Option<String> {
    use futures_util::StreamExt;
    let next = tokio::time::timeout(Duration::from_millis(800), socket.next()).await;
    next.ok()
        .map(|m| m.expect("open").expect("message").to_string())
}

#[tokio::test]
async fn t22_events_tell_of_a_changed_screen() {
    let server = serve().await;
    server.create("a").await;
    server.start("a").await;

    let mut socket = listen(&server, "a", Some(&server.url))
        .await
        .expect("socket");
    assert_eq!(
        heard(&mut socket).await,
        None,
        "nothing while nothing changes"
    );
    server.engine.script().screen = Some("more".into());
    assert_eq!(
        heard(&mut socket).await.as_deref(),
        Some(r#"{"channel":"terminal"}"#)
    );
    assert_eq!(heard(&mut socket).await, None, "told once");

    assert_eq!(
        listen(&server, "a", Some("http://evil.example"))
            .await
            .err(),
        Some(403)
    );
    assert_eq!(listen(&server, "ghost", None).await.err(), Some(404));

    // zuisd closes what is open when it goes.
    server.app.close_sockets();
    use futures_util::StreamExt;
    let end = tokio::time::timeout(Duration::from_secs(2), socket.next()).await;
    assert!(!matches!(end.expect("still open"), Some(Ok(m)) if m.is_text()));
}

#[tokio::test]
async fn t23_events_tell_of_a_written_transcript() {
    let server = serve().await;
    server.create("a").await;
    server.start("a").await;
    let bot = server.client.bot("a").await.expect("bot");
    let id = bot.agent_session.expect("a conversation");
    let home = server
        .dir
        .path()
        .join("bots/a")
        .canonicalize()
        .expect("home");
    let there = server
        .dir
        .path()
        .join("config/projects")
        .join(slug(home.to_str().expect("utf8")).expect("slug"));
    std::fs::create_dir_all(&there).expect("dir");

    let mut socket = listen(&server, "a", None).await.expect("socket");
    assert_eq!(heard(&mut socket).await, None, "nothing saved yet");
    let file = there.join(format!("{id}.jsonl"));
    for text in ["{}\n", "{}\n{}\n"] {
        std::fs::write(&file, text).expect("file");
        assert_eq!(
            heard(&mut socket).await.as_deref(),
            Some(r#"{"channel":"transcript"}"#)
        );
        assert_eq!(heard(&mut socket).await, None, "told once");
    }
}

#[tokio::test]
async fn teams_are_read_and_replaced_as_one_document() {
    let s = serve().await;
    s.create("a").await;
    s.create("b").await;
    let empty = s.client.teams().await.expect("get");
    assert_eq!((empty.version, empty.rev, empty.teams.len()), (1, 0, 0));

    let json = [("content-type", "application/json")];
    let put = async |body: &str| {
        let (status, body, _) = s.raw(Method::PUT, "/v1/teams", &json, body).await;
        let code = body["error"]["code"].as_str().unwrap_or("").to_owned();
        (status.as_u16(), code, body)
    };
    let team = |id: &str, name: &str, members: &str| {
        format!(r#"{{"id":"{id}","name":"{name}","members":[{members}]}}"#)
    };
    let doc = |version: u32, rev: u64, teams: &[String]| {
        let teams = teams.join(",");
        format!(r#"{{"version":{version},"rev":{rev},"teams":[{teams}]}}"#)
    };

    let first = doc(1, 0, &[team("1", "  Docs  ", r#""a","b""#)]);
    let (status, _, stored) = put(&first).await;
    assert_eq!((status, &stored["rev"]), (200, &Value::from(1)));
    assert_eq!(stored["teams"][0]["name"], "Docs");
    let (status, code, _) = put(&first).await;
    assert_eq!((status, code.as_str()), (409, "stale_rev"));

    let long = "x".repeat(61);
    let many: Vec<_> = (0..201)
        .map(|n| team(&n.to_string(), &n.to_string(), ""))
        .collect();
    let refused = [
        doc(2, 1, &[]),
        doc(1, 1, &[team("", "A", "")]),
        doc(1, 1, &[team(&"i".repeat(65), "A", "")]),
        doc(1, 1, &[team("1", "A", ""), team("1", "B", "")]),
        doc(1, 1, &[team("1", "   ", "")]),
        doc(1, 1, &[team("1", &long, "")]),
        doc(1, 1, &[team("1", "Docs", ""), team("2", "docs", "")]),
        doc(1, 1, &[team("1", "A", r#""a","a""#)]),
        doc(1, 1, &[team("1", "A", r#""a""#), team("2", "B", r#""a""#)]),
        doc(1, 1, &[team("1", "A", r#""nobody""#)]),
        doc(1, 1, &[team("1", "A", r#""Not A Name""#)]),
        doc(1, 1, &many),
        r#"{"version":1,"rev":1,"teams":[],"extra":1}"#.into(),
        doc(
            1,
            1,
            &[r#"{"id":"1","name":"A","members":[],"extra":1}"#.into()],
        ),
    ];
    for body in refused {
        let (status, code, _) = put(&body).await;
        assert_eq!((status, code.as_str()), (400, "invalid_request"), "{body}");
    }
    let held = s.client.teams().await.expect("get");
    assert_eq!((held.rev, held.teams[0].members.len()), (1, 2));

    // Removing a bot takes it out and tells a writer to read again.
    s.client.remove("a", false).await.expect("remove");
    let left = s.client.teams().await.expect("get");
    assert_eq!(
        (left.rev, &left.teams[0].members[..]),
        (2, &["b".into()][..])
    );
    let mut next = left.clone();
    next.teams[0].name = "Writers".into();
    let written = s.client.put_teams(&next).await.expect("put");
    // An answer may grow; a client of today still reads it.
    let newer = r#"{"version":1,"rev":0,"teams":[{"id":"1","name":"A","members":[],"x":1}],"x":1}"#;
    serde_json::from_str::<zuis_api::TeamsDoc>(newer).expect("decodes");
    assert_eq!(
        (written.rev, written.teams[0].name.as_str()),
        (3, "Writers")
    );
}

// ---- auth (@ref PRN-11, @ref SERVER-1, @ref SERVER-5, @ref SERVER-8) ----

const ANON: (&str, &str) = ("anonymous", "");
const JSON: (&str, &str) = ("content-type", "application/json");
const FORM: (&str, &str) = ("content-type", "application/x-www-form-urlencoded");

impl Server {
    fn state(&self) -> std::path::PathBuf {
        self.dir.path().join("state")
    }

    /// A second handle on the database, to read the audit log and change clients.
    fn store(&self) -> SqliteDb {
        SqliteDb::open(&self.state().join("zuis.db")).expect("db")
    }

    fn secret(&self) -> String {
        let file = std::fs::read_to_string(self.dir.path().join("state/client"));
        let file = file.expect("client file");
        let line = file.lines().find(|l| l.starts_with("client_secret="));
        line.expect("secret")["client_secret=".len()..].to_owned()
    }

    /// A token signed with the key of this zuisd, for claims of the test's choosing.
    fn forged(&self, mutate: impl FnOnce(&mut zuis_server::auth::jwt::Claims)) -> String {
        let key = std::fs::read(self.state().join("token-key")).expect("key");
        let mut claims = zuis_server::auth::jwt::Claims::new("local", 1, now(), "j".into());
        mutate(&mut claims);
        zuis_server::auth::jwt::sign(&key, &claims)
    }

    async fn status_with(&self, bearer: &str) -> (StatusCode, Value) {
        let header = format!("Bearer {bearer}");
        let (status, body, _) = self
            .raw(Method::GET, "/v1/bots", &[("authorization", &header)], "")
            .await;
        (status, body)
    }

    async fn token_request(
        &self,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (StatusCode, Value, reqwest::header::HeaderMap) {
        let mut all = vec![ANON, FORM];
        all.extend_from_slice(headers);
        self.raw(Method::POST, "/v1/auth/token", &all, body).await
    }

    fn form(&self) -> String {
        format!(
            "grant_type=client_credentials&client_id=local&client_secret={}",
            self.secret()
        )
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("time")
        .as_secs() as i64
}

// @proves api.credential
#[tokio::test]
async fn t30_every_route_needs_a_credential_except_the_public_ones() {
    let files = [("index.html", "<p>page</p>")];
    let s = serve_ui(Some(&files)).await;
    s.create("a").await;
    let guarded = [
        (Method::GET, "/v1/health/engines"),
        (Method::GET, "/v1/profiles"),
        (Method::POST, "/v1/profiles"),
        (Method::DELETE, "/v1/profiles/p"),
        (Method::PUT, "/v1/profiles/p"),
        (Method::GET, "/v1/settings"),
        (Method::PUT, "/v1/settings"),
        (Method::GET, "/v1/bots"),
        (Method::POST, "/v1/bots"),
        (Method::GET, "/v1/bots/a"),
        (Method::DELETE, "/v1/bots/a"),
        (Method::POST, "/v1/bots/a/start"),
        (Method::POST, "/v1/bots/a/stop"),
        (Method::POST, "/v1/bots/a/messages"),
        (Method::POST, "/v1/bots/a/keys"),
        (Method::POST, "/v1/bots/a/interrupt"),
        (Method::GET, "/v1/bots/a/queue"),
        (Method::DELETE, "/v1/bots/a/queue"),
        (Method::DELETE, "/v1/bots/a/queue/1"),
        (Method::POST, "/v1/bots/a/queue/1/move"),
        (Method::POST, "/v1/bots/a/resize"),
        (Method::GET, "/v1/bots/a/events"),
        (Method::GET, "/v1/bots/a/screen"),
        (Method::GET, "/v1/bots/a/transcript"),
        (Method::GET, "/v1/bots/a/sessions"),
        (Method::GET, "/v1/teams"),
        (Method::PUT, "/v1/teams"),
        // Not a route, and not for anonymous callers to learn so.
        (Method::GET, "/v1/nothing"),
        (Method::GET, "/v1/auth/log"),
        (Method::GET, "/v1/auth/clients"),
        (Method::POST, "/v1/auth/clients"),
        (Method::POST, "/v1/auth/clients/ci/disable"),
        (Method::POST, "/v1/auth/clients/ci/enable"),
        (Method::POST, "/v1/auth/clients/ci/rotate"),
        (Method::POST, "/v1/auth/logout"),
        (Method::POST, "/v1/auth/sign-out-all"),
        (Method::POST, "/v1/auth/password"),
        (Method::POST, "/v1/auth/setup-code"),
        (Method::GET, "/v1/auth/session"),
    ];
    for (method, path) in guarded {
        // A browser while no password is set is sent to the setup; a program
        // that sent a token that does not hold is not.
        let headers = [ANON, JSON];
        let (status, body, answer) = s.raw(method.clone(), path, &headers, "{}").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        assert_eq!(body["error"]["code"], "setup_needed", "{method} {path}");
        assert_eq!(answer["www-authenticate"], "Bearer");
        let headers = [("authorization", "Bearer nope"), JSON];
        let (status, body, _) = s.raw(method.clone(), path, &headers, "{}").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        assert_eq!(body["error"]["code"], "unauthenticated", "{method} {path}");
    }
    // The public ones answer without a credential.
    for path in [
        "/openapi.json",
        "/v1/health",
        "/v1/auth/status",
        "/",
        "/bots/a",
    ] {
        let (status, _, _) = s.raw(Method::GET, path, &[ANON], "").await;
        assert_eq!(status, StatusCode::OK, "{path}");
    }
    // These are public, and not 401. OIDC is not built yet.
    for (method, path) in [
        (Method::GET, "/v1/auth/oidc/start"),
        (Method::GET, "/v1/auth/oidc/callback"),
    ] {
        let (status, _, _) = s.raw(method.clone(), path, &[ANON, JSON], "{}").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    // With the token, the same routes work.
    assert_eq!(s.status_with(&s.token).await.0, StatusCode::OK);
    // Nothing the anonymous calls asked for happened.
    assert_eq!(
        s.client
            .bots(None, None, None)
            .await
            .expect("bots")
            .items
            .len(),
        1
    );
}

#[tokio::test]
async fn t30_a_token_that_does_not_hold_is_refused_whatever_the_reason() {
    let s = serve().await;
    assert_eq!(
        s.status_with(&s.token).await.0,
        StatusCode::OK,
        "the control"
    );
    let other_key = zuis_server::auth::jwt::sign(
        b"another key, of the same length!",
        &zuis_server::auth::jwt::Claims::new("local", 1, now(), "j".into()),
    );
    for (why, token) in [
        ("junk", "not.a.token".to_owned()),
        ("empty", String::new()),
        ("another key", other_key),
        ("expired", s.forged(|c| c.exp = now() - 1)),
        ("wrong audience", s.forged(|c| c.aud = "other".into())),
        ("wrong issuer", s.forged(|c| c.iss = "other".into())),
        ("unknown client", s.forged(|c| c.sub = "nobody".into())),
        ("older generation", s.forged(|c| c.generation = 0)),
        ("newer generation", s.forged(|c| c.generation = 2)),
    ] {
        let (status, body) = s.status_with(&token).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{why}");
        assert_eq!(body["error"]["code"], "unauthenticated", "{why}");
    }
    for header in [
        "Basic bG9jYWw6eA==",
        "Token abc",
        "Bearer",
        &format!("bearer  {}x", s.token),
    ] {
        let (status, _, _) = s
            .raw(Method::GET, "/v1/bots", &[("authorization", header)], "")
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{header}");
    }
    // The scheme is not case sensitive.
    let lower = format!("bearer {}", s.token);
    let (status, _, _) = s
        .raw(Method::GET, "/v1/bots", &[("authorization", &lower)], "")
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn t30_disabling_and_rotating_end_a_token_within_a_second() {
    let s = serve().await;
    let db = s.store();
    assert!(
        zuis_store::auth::set_client_disabled(&db, "local", true)
            .await
            .expect("off")
    );
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(
        s.status_with(&s.token).await.0,
        StatusCode::UNAUTHORIZED,
        "disabled"
    );
    let (status, body, _) = s.token_request(&[], &s.form()).await;
    assert_eq!(
        (status.as_u16(), body["error"]["code"].as_str()),
        (401, Some("invalid_client"))
    );
    zuis_store::auth::set_client_disabled(&db, "local", false)
        .await
        .expect("on");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(
        s.status_with(&s.token).await.0,
        StatusCode::OK,
        "enabled again"
    );
    zuis_store::auth::rotate_client(&db, "local", "a new secret")
        .await
        .expect("rotate");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(
        s.status_with(&s.token).await.0,
        StatusCode::UNAUTHORIZED,
        "rotated"
    );
}

#[tokio::test]
async fn t30_the_token_endpoint_is_the_client_credentials_grant() {
    let s = serve().await;
    let (status, body, headers) = s.token_request(&[], &s.form()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["expires_in"], 900);
    let token = body["access_token"].as_str().expect("token");
    assert_eq!(s.status_with(token).await.0, StatusCode::OK, "it works");
    // The claims of @ref SERVER-5.
    let claims: Value = {
        let payload = token.split('.').nth(1).expect("payload");
        let bytes = zuis_server::auth::crypto::unbase64(payload).expect("base64");
        serde_json::from_slice(&bytes).expect("json")
    };
    assert_eq!(
        (
            claims["iss"].as_str(),
            claims["aud"].as_str(),
            claims["sub"].as_str(),
            claims["gen"].as_i64()
        ),
        (Some("zuisd"), Some("zuis"), Some("local"), Some(1))
    );
    assert_eq!(
        claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
        900
    );
    assert!(claims["jti"].as_str().is_some_and(|j| j.len() >= 16));
    let (_, again, _) = s.token_request(&[], &s.form()).await;
    let second: Value = {
        let payload = again["access_token"]
            .as_str()
            .expect("t")
            .split('.')
            .nth(1)
            .expect("p");
        serde_json::from_slice(&zuis_server::auth::crypto::unbase64(payload).expect("b"))
            .expect("j")
    };
    assert_ne!(claims["jti"], second["jti"], "each token has its own jti");
    let header: Value = {
        let h = token.split('.').next().expect("header");
        serde_json::from_slice(&zuis_server::auth::crypto::unbase64(h).expect("b")).expect("j")
    };
    assert_eq!(
        (header["alg"].as_str(), header["typ"].as_str()),
        (Some("HS256"), Some("at+jwt"))
    );

    // HTTP Basic works too, and so does a secret with characters to escape.
    let basic = zuis_server::auth::crypto::base64url(format!("local:{}", s.secret()).as_bytes());
    let basic = basic.replace('-', "+").replace('_', "/");
    let auth = format!("Basic {basic}");
    let body = "grant_type=client_credentials";
    let (status, _, _) = s.token_request(&[("authorization", &auth)], body).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn t30_a_bad_token_request_is_refused_with_its_own_code() {
    let s = serve().await;
    let secret = s.secret();
    type Case<'a> = (&'a str, Vec<(&'a str, &'a str)>, String, u16, &'a str);
    let cases: Vec<Case> = vec![
        (
            "wrong secret",
            vec![],
            "grant_type=client_credentials&client_id=local&client_secret=x".into(),
            401,
            "invalid_client",
        ),
        (
            "unknown client",
            vec![],
            format!("grant_type=client_credentials&client_id=nobody&client_secret={secret}"),
            401,
            "invalid_client",
        ),
        (
            "no credentials",
            vec![],
            "grant_type=client_credentials".into(),
            401,
            "invalid_client",
        ),
        (
            "no grant",
            vec![],
            format!("client_id=local&client_secret={secret}"),
            400,
            "invalid_request",
        ),
        (
            "another grant",
            vec![],
            format!("grant_type=password&client_id=local&client_secret={secret}"),
            400,
            "invalid_request",
        ),
        (
            "a name twice",
            vec![],
            format!(
                "grant_type=client_credentials&client_id=local&client_id=local&client_secret={secret}"
            ),
            400,
            "invalid_request",
        ),
        (
            "a bad escape",
            vec![],
            "grant_type=%zz".into(),
            400,
            "invalid_request",
        ),
        (
            "two ways",
            vec![("authorization", "Basic bG9jYWw6eA==")],
            format!("grant_type=client_credentials&client_id=local&client_secret={secret}"),
            400,
            "invalid_request",
        ),
        (
            "bad Basic",
            vec![("authorization", "Basic !!")],
            "grant_type=client_credentials".into(),
            400,
            "invalid_request",
        ),
    ];
    for (why, headers, body, status, code) in cases {
        let (got, answer, _) = s.token_request(&headers, &body).await;
        assert_eq!(
            (got.as_u16(), answer["error"]["code"].as_str()),
            (status, Some(code)),
            "{why}"
        );
        // Tokens are never handed out on a refusal.
        assert!(answer.get("access_token").is_none(), "{why}");
        // A refused try holds the client up for a second: let it pass.
        tokio::time::sleep(Duration::from_millis(1100)).await;
    }
    // Only the form type is taken here, and a form is not taken elsewhere.
    let (status, body, _) = s
        .raw(Method::POST, "/v1/auth/token", &[ANON, JSON], "{}")
        .await;
    assert_eq!(
        (status.as_u16(), body["error"]["code"].as_str()),
        (415, Some("unsupported_media_type"))
    );
    let (status, _, _) = s.raw(Method::POST, "/v1/bots", &[FORM], "name=a").await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn t30_a_wrong_secret_makes_the_next_try_wait() {
    let s = serve().await;
    let wrong = "grant_type=client_credentials&client_id=local&client_secret=x";
    let (status, _, _) = s.token_request(&[], wrong).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Even the right secret waits its turn.
    let (status, body, headers) = s.token_request(&[], &s.form()).await;
    assert_eq!(
        (status.as_u16(), body["error"]["code"].as_str()),
        (429, Some("too_many_attempts"))
    );
    assert_eq!(headers["retry-after"], "1");
    assert_eq!(body["error"]["retry_safe"], true);
    // Another client is not held up by it.
    let (status, _, _) = s
        .token_request(
            &[],
            "grant_type=client_credentials&client_id=b&client_secret=x",
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let (status, _, _) = s.token_request(&[], &s.form()).await;
    assert_eq!(status, StatusCode::OK);
    // A bearer token never counts.
    for _ in 0..40 {
        assert_eq!(s.status_with(&s.token).await.0, StatusCode::OK);
    }
}

#[tokio::test]
async fn t30_with_a_cap_the_tries_of_a_minute_are_taken_in_all() {
    let s = serve_full(tempfile::tempdir().expect("dir"), None, None, 0, Some(30)).await;
    for i in 0..30 {
        // A new name each time, so that no client waits on its own.
        let body = format!("grant_type=client_credentials&client_id=c{i}&client_secret=x");
        let (status, _, _) = s.token_request(&[], &body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{i}");
    }
    let (status, body, _) = s.token_request(&[], &s.form()).await;
    assert_eq!(
        (status.as_u16(), body["error"]["code"].as_str()),
        (429, Some("too_many_attempts"))
    );
}

#[tokio::test]
async fn t30_without_a_cap_a_hundred_good_token_requests_work() {
    let s = serve().await;
    for i in 0..100 {
        let (status, _, _) = s.token_request(&[], &s.form()).await;
        assert_eq!(status, StatusCode::OK, "{i}");
    }
}

#[tokio::test]
async fn t30_with_the_cap_set_the_31st_good_token_request_is_429() {
    let s = serve_full(tempfile::tempdir().expect("dir"), None, None, 0, Some(30)).await;
    for i in 0..30 {
        let (status, _, _) = s.token_request(&[], &s.form()).await;
        assert_eq!(status, StatusCode::OK, "{i}");
    }
    let (status, body, _) = s.token_request(&[], &s.form()).await;
    assert_eq!(
        (status.as_u16(), body["error"]["code"].as_str()),
        (429, Some("too_many_attempts"))
    );
}

#[tokio::test]
async fn t30_wrong_secrets_wait_with_the_cap_and_without_it() {
    for cap in [None, Some(30)] {
        let s = serve_full(tempfile::tempdir().expect("dir"), None, None, 0, cap).await;
        let wrong = "grant_type=client_credentials&client_id=local&client_secret=x";
        let (status, _, _) = s.token_request(&[], wrong).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{cap:?}");
        let (status, body, _) = s.token_request(&[], &s.form()).await;
        assert_eq!(
            (status.as_u16(), body["error"]["code"].as_str()),
            (429, Some("too_many_attempts")),
            "{cap:?}"
        );
    }
}

#[tokio::test]
async fn t30_status_says_how_to_get_a_token() {
    let s = serve().await;
    let (status, body, _) = s.raw(Method::GET, "/v1/auth/status", &[ANON], "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"auth": true, "ways": ["token", "password"], "token_url": format!("{}/v1/auth/token", s.url), "oidc": null})
    );
}

#[tokio::test]
async fn t30_writes_and_failed_token_requests_are_audited_without_text() {
    let s = serve().await;
    s.create("a").await;
    let (status, _, _) = s
        .raw(
            Method::POST,
            "/v1/bots",
            &[JSON],
            r#"{"name":"a","profile":"claude"}"#,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    s.start("a").await;
    let text = "a-very-private-message-text";
    s.client.send("a", text).await.expect("send");
    s.client.bots(None, None, None).await.expect("a read");
    // Not a handler: no row.
    let (status, _, _) = s
        .raw(Method::POST, "/v1/bots/a/events", &[JSON], "{}")
        .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let (status, _, _) = s.raw(Method::POST, "/v1/bots", &[ANON, JSON], "{}").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    s.token_request(
        &[],
        "grant_type=client_credentials&client_id=mallory&client_secret=x",
    )
    .await;

    let rows = zuis_store::auth::audit_newest(&s.store(), 100)
        .await
        .expect("log");
    let line = |r: &zuis_store::auth::Audit| {
        format!(
            "{} {} {:?} {:?} {:?} {}",
            r.via, r.action, r.actor, r.target, r.size, r.outcome
        )
    };
    let got: Vec<String> = rows.iter().rev().map(line).collect();
    assert_eq!(
        got,
        [
            r#"client-local POST /v1/bots Some("local") None None ok"#,
            r#"client-local POST /v1/bots Some("local") None None failed:409"#,
            r#"client-local POST /v1/bots/{name}/start Some("local") Some("a") None ok"#,
            r#"client-local POST /v1/bots/{name}/messages Some("local") Some("a") Some(27) ok"#,
            r#"client-local POST /v1/auth/token Some("mallory") None None failed:401"#,
        ]
    );
    let all = format!("{rows:?}");
    assert!(
        !all.contains(text),
        "the text of a message is never written"
    );
    assert!(rows.iter().all(|r| r.at >= now() - 60));
}

#[tokio::test]
async fn t30_a_good_token_request_is_audited_too() {
    let s = serve().await;
    s.token_request(&[], &s.form()).await;
    let rows = zuis_store::auth::audit_newest(&s.store(), 10)
        .await
        .expect("log");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].actor.as_deref(), rows[0].outcome.as_str()),
        (Some("local"), "ok")
    );
    assert!(!format!("{rows:?}").contains(&s.secret()));
}

#[tokio::test]
async fn t30_the_events_socket_needs_a_token_and_ends_with_it() {
    use tokio_tungstenite::tungstenite::{Error, client::IntoClientRequest};
    let s = serve().await;
    s.create("a").await;
    let url = format!("{}/v1/bots/a/events", s.url.replace("http", "ws"));
    // No credential: refused before the upgrade. A token in the URL is not read.
    for url in [url.clone(), format!("{url}?access_token={}", s.token)] {
        let request = url.into_client_request().expect("request");
        match tokio_tungstenite::connect_async(request).await {
            Err(Error::Http(answer)) => assert_eq!(answer.status(), 401),
            other => panic!("{other:?}"),
        }
    }
    let mut socket = listen(&s, "a", None).await.expect("with a token");
    // Ending the client ends the socket at the next look.
    let db = s.store();
    zuis_store::auth::set_client_disabled(&db, "local", true)
        .await
        .expect("off");
    use futures_util::StreamExt;
    let closed = tokio::time::timeout(Duration::from_secs(4), async {
        while let Some(Ok(message)) = socket.next().await {
            if message.is_close() {
                break;
            }
        }
    })
    .await;
    assert!(closed.is_ok(), "the socket stayed open");
}

// ---- machine clients (@ref SERVER-5) ----

impl Server {
    async fn clients(&self, method: Method, path: &str, body: &str) -> (StatusCode, Value) {
        let (status, body, _) = self.raw(method, path, &[JSON], body).await;
        (status, body)
    }

    async fn token_of(&self, name: &str, secret: &str) -> (StatusCode, Value) {
        let form = format!("grant_type=client_credentials&client_id={name}&client_secret={secret}");
        let (status, body, _) = self.token_request(&[], &form).await;
        (status, body)
    }
}

fn code(body: &Value) -> Option<&str> {
    body["error"]["code"].as_str()
}

#[tokio::test]
async fn t32_a_client_is_made_listed_and_its_secret_is_shown_once() {
    let s = serve().await;
    let (status, body) = s
        .clients(Method::POST, "/v1/auth/clients", r#"{"name":"ci-1"}"#)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        (
            body["name"].as_str(),
            body["generation"].as_i64(),
            body["disabled"].as_bool()
        ),
        (Some("ci-1"), Some(1), Some(false))
    );
    let secret = body["secret"].as_str().expect("secret").to_owned();
    assert!(secret.len() >= 40);
    assert!(
        body["created_at"]
            .as_str()
            .is_some_and(|t| t.ends_with('Z'))
    );

    let (status, got) = s.token_of("ci-1", &secret).await;
    assert_eq!(status, StatusCode::OK, "{got}");
    let bearer = got["access_token"].as_str().expect("token");
    assert_eq!(
        s.status_with(bearer).await.0,
        StatusCode::OK,
        "the new client is let in"
    );

    let (status, list) = s.clients(Method::GET, "/v1/auth/clients", "").await;
    assert_eq!(status, StatusCode::OK);
    let mut names: Vec<_> = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["ci-1", "local"]);
    assert!(
        !list.to_string().contains(&secret),
        "a list never holds a secret"
    );
    assert!(
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c.get("secret").is_none())
    );
}

#[tokio::test]
async fn t32_a_bad_or_taken_name_is_refused() {
    let s = serve().await;
    let long = "a".repeat(33);
    for name in ["", "CI", "1a", "-a", "a b", "a_b", "é", long.as_str()] {
        let body = json!({ "name": name }).to_string();
        let (status, got) = s.clients(Method::POST, "/v1/auth/clients", &body).await;
        assert_eq!(
            (status.as_u16(), code(&got)),
            (400, Some("invalid_request")),
            "{name:?}"
        );
    }
    for body in ["{}", r#"{"name":"a","id":"b"}"#, "[]", "x"] {
        let (status, got) = s.clients(Method::POST, "/v1/auth/clients", body).await;
        assert_eq!(
            (status.as_u16(), code(&got)),
            (400, Some("invalid_request")),
            "{body}"
        );
    }
    let (status, _) = s
        .clients(Method::POST, "/v1/auth/clients", r#"{"name":"b"}"#)
        .await;
    assert_eq!(status, StatusCode::CREATED);
    for taken in ["b", "local"] {
        let body = json!({ "name": taken }).to_string();
        let (status, got) = s.clients(Method::POST, "/v1/auth/clients", &body).await;
        assert_eq!(
            (status.as_u16(), code(&got)),
            (409, Some("client_exists")),
            "{taken}"
        );
    }
    assert_eq!(
        s.clients(Method::GET, "/v1/auth/clients", "").await.1["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn t32_disabling_and_rotating_take_effect_at_once() {
    let s = serve().await;
    let (_, made) = s
        .clients(Method::POST, "/v1/auth/clients", r#"{"name":"ci"}"#)
        .await;
    let secret = made["secret"].as_str().unwrap().to_owned();
    let (_, got) = s.token_of("ci", &secret).await;
    let first = got["access_token"].as_str().unwrap().to_owned();
    assert_eq!(s.status_with(&first).await.0, StatusCode::OK);

    let (status, off) = s
        .clients(Method::POST, "/v1/auth/clients/ci/disable", "{}")
        .await;
    assert_eq!(
        (status, off["disabled"].as_bool()),
        (StatusCode::OK, Some(true))
    );
    // No wait: this zuisd forgot what it knew of the client.
    assert_eq!(s.status_with(&first).await.0, StatusCode::UNAUTHORIZED);
    let (status, refused) = s.token_of("ci", &secret).await;
    assert_eq!(
        (status.as_u16(), code(&refused)),
        (401, Some("invalid_client"))
    );
    let (status, on) = s
        .clients(Method::POST, "/v1/auth/clients/ci/enable", "{}")
        .await;
    assert_eq!(
        (status, on["disabled"].as_bool()),
        (StatusCode::OK, Some(false))
    );
    assert_eq!(
        s.status_with(&first).await.0,
        StatusCode::OK,
        "the same token holds again"
    );

    let (status, rotated) = s
        .clients(Method::POST, "/v1/auth/clients/ci/rotate", "{}")
        .await;
    assert_eq!(
        (status, rotated["generation"].as_i64()),
        (StatusCode::OK, Some(2))
    );
    let new_secret = rotated["secret"].as_str().unwrap().to_owned();
    assert_ne!(new_secret, secret);
    assert_eq!(
        s.status_with(&first).await.0,
        StatusCode::UNAUTHORIZED,
        "its old tokens ended"
    );
    // The refused try above held `ci` up for a second.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(
        s.token_of("ci", &secret).await.0,
        StatusCode::UNAUTHORIZED,
        "the old secret"
    );
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let (status, got) = s.token_of("ci", &new_secret).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        s.status_with(got["access_token"].as_str().unwrap()).await.0,
        StatusCode::OK
    );

    for action in ["disable", "enable", "rotate"] {
        let path = format!("/v1/auth/clients/nobody/{action}");
        let (status, body) = s.clients(Method::POST, &path, "{}").await;
        assert_eq!(
            (status.as_u16(), code(&body)),
            (404, Some("client_not_found")),
            "{action}"
        );
    }
}

#[tokio::test]
async fn t32_local_is_not_disabled_while_it_is_the_only_way_in() {
    let s = serve().await;
    let (status, body) = s
        .clients(Method::POST, "/v1/auth/clients/local/disable", "{}")
        .await;
    assert_eq!((status.as_u16(), code(&body)), (409, Some("client_in_use")));
    assert_eq!(
        s.status_with(&s.token).await.0,
        StatusCode::OK,
        "still let in"
    );
    // Another client that is off does not count.
    s.clients(Method::POST, "/v1/auth/clients", r#"{"name":"ci"}"#)
        .await;
    s.clients(Method::POST, "/v1/auth/clients/ci/disable", "{}")
        .await;
    let (status, _) = s
        .clients(Method::POST, "/v1/auth/clients/local/disable", "{}")
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    s.clients(Method::POST, "/v1/auth/clients/ci/enable", "{}")
        .await;
    let (status, body) = s
        .clients(Method::POST, "/v1/auth/clients/local/disable", "{}")
        .await;
    assert_eq!(
        (status, body["disabled"].as_bool()),
        (StatusCode::OK, Some(true))
    );
    assert_eq!(s.status_with(&s.token).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn t32_rotating_local_writes_the_client_file_again_and_disabling_leaves_it() {
    use std::os::unix::fs::PermissionsExt;
    let s = serve().await;
    let file = s.dir.path().join("state/client");
    let before = std::fs::read_to_string(&file).expect("file");
    s.clients(Method::POST, "/v1/auth/clients", r#"{"name":"ci"}"#)
        .await;
    // Rotating another client does not touch it.
    s.clients(Method::POST, "/v1/auth/clients/ci/rotate", "{}")
        .await;
    assert_eq!(std::fs::read_to_string(&file).expect("file"), before);

    let (status, body) = s
        .clients(Method::POST, "/v1/auth/clients/local/rotate", "{}")
        .await;
    assert_eq!(status, StatusCode::OK);
    let secret = body["secret"].as_str().unwrap();
    let after = std::fs::read_to_string(&file).expect("file");
    assert_eq!(after, format!("client_id=local\nclient_secret={secret}\n"));
    assert_ne!(after, before);
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(s.secret(), secret);
    assert_eq!(
        s.token_of("local", secret).await.0,
        StatusCode::OK,
        "the file's secret works"
    );
    let dir = file.parent().unwrap();
    let temporary = std::fs::read_dir(dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")
        })
        .count();
    assert_eq!(temporary, 0, "no temporary file is left");

    // The rotation ended the token of the test, so it asks for a new one.
    let (_, got) = s.token_of("local", secret).await;
    let bearer = format!("Bearer {}", got["access_token"].as_str().unwrap());
    let headers = [JSON, ("authorization", bearer.as_str())];
    let as_local = |path: &'static str| s.raw(Method::POST, path, &headers, "{}");
    let (status, _, _) = as_local("/v1/auth/clients/ci/enable").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = as_local("/v1/auth/clients/local/disable").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        std::fs::read_to_string(&file).expect("file"),
        after,
        "disabling leaves the file"
    );
}

#[tokio::test]
async fn t32_client_changes_are_audited_by_name_and_never_with_a_secret() {
    let s = serve().await;
    let (_, made) = s
        .clients(Method::POST, "/v1/auth/clients", r#"{"name":"ci"}"#)
        .await;
    let (_, rotated) = s
        .clients(Method::POST, "/v1/auth/clients/ci/rotate", "{}")
        .await;
    s.clients(Method::POST, "/v1/auth/clients/ci/disable", "{}")
        .await;
    s.clients(Method::POST, "/v1/auth/clients/nobody/enable", "{}")
        .await;
    s.clients(Method::GET, "/v1/auth/clients", "").await;
    let rows = zuis_store::auth::audit_newest(&s.store(), 100)
        .await
        .expect("log");
    let got: Vec<String> = rows
        .iter()
        .rev()
        .map(|r| {
            format!(
                "{} {:?} {} {}",
                r.action,
                r.target.as_deref().unwrap_or("-"),
                r.actor.as_deref().unwrap_or("-"),
                r.outcome
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            r#"POST /v1/auth/clients "-" local ok"#,
            r#"POST /v1/auth/clients/{name}/rotate "ci" local ok"#,
            r#"POST /v1/auth/clients/{name}/disable "ci" local ok"#,
            r#"POST /v1/auth/clients/{name}/enable "nobody" local failed:404"#,
        ]
    );
    let all = format!("{rows:?}");
    for secret in [&made["secret"], &rotated["secret"]] {
        assert!(!all.contains(secret.as_str().unwrap()));
    }
}

// ---- browsers: the password, sessions and CSRF (@ref SERVER-5, @ref SERVER-8) ----

const PASSWORD: &str = "a long enough password";

/// A browser that is signed in.
struct Browser {
    /// `name=value`, as the browser sends it.
    cookie: String,
    csrf: String,
}

impl Server {
    /// A setup code, asked for with the token of `local`.
    async fn code(&self) -> String {
        let (status, body, _) = self
            .raw(Method::POST, "/v1/auth/setup-code", &[JSON], "{}")
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["code"].as_str().expect("code").to_owned()
    }

    /// A request from a page of zuisd's own, with or without a session.
    async fn page(
        &self,
        method: Method,
        path: &str,
        who: Option<&Browser>,
        body: &str,
    ) -> (StatusCode, Value, reqwest::header::HeaderMap) {
        let origin = self.url.clone();
        let mut headers = vec![ANON, JSON, ("origin", origin.as_str())];
        let cookie;
        let csrf;
        if let Some(who) = who {
            cookie = who.cookie.clone();
            csrf = who.csrf.clone();
            headers.push(("cookie", cookie.as_str()));
            headers.push(("x-zuis-csrf", csrf.as_str()));
        }
        self.raw(method, path, &headers, body).await
    }

    /// Sets the password with a new code, and signs in.
    async fn sign_up(&self) -> Browser {
        let body = json!({"code": self.code().await, "password": PASSWORD}).to_string();
        let (status, answer, headers) =
            self.page(Method::POST, "/v1/auth/setup", None, &body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        browser_of(&answer, &headers)
    }

    async fn log_in(&self, password: &str) -> (StatusCode, Value, reqwest::header::HeaderMap) {
        let body = json!({"password": password}).to_string();
        self.page(Method::POST, "/v1/auth/login", None, &body).await
    }
}

fn browser_of(body: &Value, headers: &reqwest::header::HeaderMap) -> Browser {
    let set = headers["set-cookie"].to_str().expect("cookie");
    Browser {
        cookie: set.split(';').next().expect("pair").to_owned(),
        csrf: body["csrf"].as_str().expect("csrf").to_owned(),
    }
}

#[tokio::test]
async fn t40_the_setup_code_sets_the_password_and_signs_in() {
    let s = serve().await;
    // No code that is guessed works, and a short password costs no try.
    let body = json!({"code": "ABCDEFGH", "password": PASSWORD}).to_string();
    let (status, answer, _) = s.page(Method::POST, "/v1/auth/setup", None, &body).await;
    assert_eq!(
        (status.as_u16(), code(&answer)),
        (400, Some("setup_code_invalid"))
    );
    let one = s.code().await;
    let short = json!({"code": one, "password": "eleven char"}).to_string();
    let (status, answer, _) = s.page(Method::POST, "/v1/auth/setup", None, &short).await;
    assert_eq!(
        (status.as_u16(), code(&answer)),
        (400, Some("invalid_request"))
    );
    let long = json!({"code": one, "password": "x".repeat(1025)}).to_string();
    let (status, _, _) = s.page(Method::POST, "/v1/auth/setup", None, &long).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let good = json!({"code": one.to_lowercase(), "password": PASSWORD}).to_string();
    let (status, answer, headers) = s.page(Method::POST, "/v1/auth/setup", None, &good).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["via"], "web-password");
    assert_eq!(answer["actor"], Value::Null);
    let cookie = headers["set-cookie"].to_str().expect("cookie");
    assert!(cookie.starts_with("__Host-zuis_session="), "{cookie}");
    for part in [
        "HttpOnly",
        "Secure",
        "SameSite=Lax",
        "Path=/",
        "Max-Age=604800",
    ] {
        assert!(cookie.contains(part), "{part} in {cookie}");
    }
    assert!(!cookie.contains("Domain"), "{cookie}");
    assert_eq!(headers["cache-control"], "no-store");

    // The code worked once.
    let (status, answer, _) = s.page(Method::POST, "/v1/auth/setup", None, &good).await;
    assert_eq!((status.as_u16(), code(&answer)), (409, Some("setup_done")));
    // Only a hash of the cookie and an argon2id hash of the password are kept.
    let db = s.store();
    let hash = zuis_store::auth::password_hash(&db)
        .await
        .expect("hash")
        .expect("set");
    assert!(
        hash.starts_with("$argon2id$") && !hash.contains(PASSWORD),
        "{hash}"
    );
    let value = cookie.split(['=', ';']).nth(1).expect("value");
    let sessions = zuis_store::auth::sessions(&db).await.expect("sessions");
    assert_eq!(sessions.len(), 1);
    assert!(
        zuis_store::auth::session(&db, value)
            .await
            .expect("read")
            .is_some()
    );
}

#[tokio::test]
async fn t40_five_wrong_tries_void_the_code() {
    let s = serve().await;
    let real = s.code().await;
    for _ in 0..5 {
        let body = json!({"code": "WRONG000", "password": PASSWORD}).to_string();
        let (status, _, _) = s.page(Method::POST, "/v1/auth/setup", None, &body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let body = json!({"code": real, "password": PASSWORD}).to_string();
    let (status, answer, _) = s.page(Method::POST, "/v1/auth/setup", None, &body).await;
    assert_eq!(
        (status.as_u16(), code(&answer)),
        (400, Some("setup_code_invalid"))
    );
    assert_eq!(
        zuis_store::auth::password_hash(&s.store())
            .await
            .expect("hash"),
        None
    );
}

// @proves api.csrf
#[tokio::test]
async fn t40_a_session_reads_and_a_write_needs_the_csrf_value_and_an_own_origin() {
    let s = serve().await;
    let who = s.sign_up().await;
    let (status, body, _) = s
        .page(Method::GET, "/v1/auth/session", Some(&who), "")
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (body["via"].as_str(), body["csrf"].as_str()),
        (Some("web-password"), Some(who.csrf.as_str()))
    );
    let (status, _, _) = s.page(Method::GET, "/v1/bots", Some(&who), "").await;
    assert_eq!(status, StatusCode::OK);

    let make = json!({"name": "a", "profile": "claude"}).to_string();
    let cookie = who.cookie.as_str();
    let wrong = ["not-it", ""];
    for (headers, why) in [
        (
            vec![ANON, JSON, ("cookie", cookie), ("origin", s.url.as_str())],
            "no csrf",
        ),
        (
            vec![
                ANON,
                JSON,
                ("cookie", cookie),
                ("origin", s.url.as_str()),
                ("x-zuis-csrf", wrong[0]),
            ],
            "wrong csrf",
        ),
        (
            vec![
                ANON,
                JSON,
                ("cookie", cookie),
                ("x-zuis-csrf", who.csrf.as_str()),
            ],
            "no origin",
        ),
        (
            vec![
                ANON,
                JSON,
                ("cookie", cookie),
                ("origin", "http://evil.example"),
                ("x-zuis-csrf", who.csrf.as_str()),
            ],
            "other origin",
        ),
        (
            vec![
                ANON,
                JSON,
                ("cookie", cookie),
                ("origin", "null"),
                ("x-zuis-csrf", who.csrf.as_str()),
            ],
            "null origin",
        ),
    ] {
        let (status, body, _) = s.raw(Method::POST, "/v1/bots", &headers, &make).await;
        assert_eq!(
            (status.as_u16(), code(&body)),
            (403, Some("csrf_failed")),
            "{why}"
        );
    }
    assert!(
        s.client
            .bots(None, None, None)
            .await
            .expect("bots")
            .items
            .is_empty()
    );
    let (status, body, _) = s.page(Method::POST, "/v1/bots", Some(&who), &make).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // A token needs neither.
    let (status, _, _) = s.raw(Method::DELETE, "/v1/bots/a", &[], "").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn t40_a_write_with_a_session_accepts_the_origin_of_the_public_url_and_no_other() {
    let s = serve_with(
        tempfile::tempdir().expect("dir"),
        None,
        Some("https://zuis.example.com"),
    )
    .await;
    let who = s.sign_up().await;
    let make = |name: &str| json!({"name": name, "profile": "claude"}).to_string();
    let write = |origin: &'static str, name: &'static str| {
        let headers = vec![
            ANON,
            JSON,
            ("cookie", who.cookie.as_str()),
            ("origin", origin),
            ("x-zuis-csrf", who.csrf.as_str()),
        ];
        let body = make(name);
        let s = &s;
        async move { s.raw(Method::POST, "/v1/bots", &headers, &body).await }
    };
    // The page of the public address writes, though the request names the
    // address zuisd listens on: a proxy in front is the common case.
    let (status, body, _) = write("https://zuis.example.com", "a").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body, _) = write("https://evil.example", "b").await;
    assert_eq!((status.as_u16(), code(&body)), (403, Some("csrf_failed")));
    // The scheme counts: the same host over http is not the public address.
    let (status, body, _) = write("http://zuis.example.com", "c").await;
    assert_eq!((status.as_u16(), code(&body)), (403, Some("csrf_failed")));
}

#[tokio::test]
async fn t40_login_checks_the_password_and_waits_longer_after_each_failure() {
    let s = serve().await;
    // No password yet.
    let (status, body, _) = s.log_in(PASSWORD).await;
    assert_eq!((status.as_u16(), code(&body)), (401, Some("setup_needed")));
    s.sign_up().await;
    let (status, body, headers) = s.log_in("not the password!").await;
    assert_eq!(
        (status.as_u16(), code(&body)),
        (401, Some("unauthenticated"))
    );
    assert!(headers.get("set-cookie").is_none());
    // The next try waits, also with the right password.
    let (status, body, headers) = s.log_in(PASSWORD).await;
    assert_eq!(
        (status.as_u16(), code(&body)),
        (429, Some("too_many_attempts"))
    );
    assert_eq!(headers["retry-after"], "1");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let (status, body, headers) = s.log_in(PASSWORD).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        headers["set-cookie"]
            .to_str()
            .expect("cookie")
            .starts_with("__Host-zuis_session=")
    );
    // Every login is a session of its own.
    assert_eq!(
        zuis_store::auth::sessions(&s.store())
            .await
            .expect("all")
            .len(),
        2
    );
}

#[tokio::test]
async fn t40_a_session_ends_after_12_hours_idle_and_7_days_in_all() {
    let s = serve().await;
    s.sign_up().await;
    let db = s.store();
    let now = now();
    let make = |name: &'static str, created: i64, used: i64| {
        let db = &db;
        async move {
            let cookie = format!("{name}-cookie-value");
            zuis_store::auth::add_session(db, &cookie, "csrf", "web-password", None, created)
                .await
                .expect("session");
            zuis_store::auth::touch_session(db, &cookie, used)
                .await
                .expect("touch");
            Browser {
                cookie: format!("__Host-zuis_session={cookie}"),
                csrf: "csrf".into(),
            }
        }
    };
    let fresh = make("fresh", now - 100, now - 100).await;
    let near_idle = make("near-idle", now - 3600, now - (12 * 3600 - 30)).await;
    let idle = make("idle", now - 3600, now - 12 * 3600).await;
    let near_old = make("near-old", now - (7 * 86400 - 30), now - 10).await;
    let old = make("old", now - 7 * 86400, now - 10).await;
    for (who, alive, why) in [
        (&fresh, true, "fresh"),
        (&near_idle, true, "just under 12 h idle"),
        (&idle, false, "12 h idle"),
        (&near_old, true, "just under 7 d"),
        (&old, false, "7 d"),
    ] {
        let (status, body, _) = s.page(Method::GET, "/v1/bots", Some(who), "").await;
        assert_eq!(status == StatusCode::OK, alive, "{why}: {body}");
        if !alive {
            assert_eq!(code(&body), Some("unauthenticated"), "{why}");
        }
    }
    // An ended session is removed, not only refused.
    let cookie = idle.cookie.split('=').nth(1).expect("value");
    assert!(
        zuis_store::auth::session(&db, cookie)
            .await
            .expect("read")
            .is_none()
    );
    // Use keeps a session going: its last use moved up.
    let value = near_idle.cookie.split('=').nth(1).expect("value");
    let seen = zuis_store::auth::session(&db, value)
        .await
        .expect("read")
        .expect("there");
    assert!(seen.last_used_at >= now - 5, "{}", seen.last_used_at - now);
}

#[tokio::test]
async fn t40_logout_sign_out_all_and_a_password_change() {
    let s = serve().await;
    let first = s.sign_up().await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let (_, body, headers) = s.log_in(PASSWORD).await;
    let second = browser_of(&body, &headers);
    let alive = |who: &Browser| {
        let who = Browser {
            cookie: who.cookie.clone(),
            csrf: who.csrf.clone(),
        };
        let s = &s;
        async move { s.page(Method::GET, "/v1/bots", Some(&who), "").await.0 == StatusCode::OK }
    };
    // A password change ends the others but not the one that made it.
    let change = json!({"current": PASSWORD, "new": "another long password"}).to_string();
    let (status, body, _) = s
        .page(Method::POST, "/v1/auth/password", Some(&first), &change)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(alive(&first).await);
    assert!(!alive(&second).await);
    // The old password is gone, the new one is the password.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(s.log_in(PASSWORD).await.0, StatusCode::UNAUTHORIZED);
    tokio::time::sleep(Duration::from_millis(2100)).await;
    let (status, body, headers) = s.log_in("another long password").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let third = browser_of(&body, &headers);

    // A wrong current password changes nothing.
    let bad = json!({"current": "not the password", "new": "yet another password"}).to_string();
    let (status, body, _) = s
        .page(Method::POST, "/v1/auth/password", Some(&first), &bad)
        .await;
    assert_eq!(
        (status.as_u16(), code(&body)),
        (400, Some("invalid_request"))
    );

    let (status, _, headers) = s
        .page(Method::POST, "/v1/auth/logout", Some(&third), "{}")
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(
        headers["set-cookie"]
            .to_str()
            .expect("cookie")
            .contains("Max-Age=0")
    );
    assert!(!alive(&third).await);
    assert!(alive(&first).await, "logout ends one session only");

    let (status, _, _) = s
        .page(Method::POST, "/v1/auth/sign-out-all", Some(&first), "{}")
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!alive(&first).await);
    assert!(
        zuis_store::auth::sessions(&s.store())
            .await
            .expect("all")
            .is_empty()
    );
}

#[tokio::test]
async fn t40_a_new_setup_code_resets_the_password_and_ends_every_session() {
    let s = serve().await;
    let old = s.sign_up().await;
    // A browser cannot ask: it needs a credential, and the cookie holds.
    let (status, body, _) = s
        .page(Method::POST, "/v1/auth/setup-code", Some(&old), "{}")
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // With no code in play, and a password set, there is nothing to set up.
    let (status, body, _) = s
        .page(
            Method::POST,
            "/v1/auth/setup",
            None,
            &json!({"code": "ABCDEFGH", "password": PASSWORD}).to_string(),
        )
        .await;
    assert_eq!(
        (status.as_u16(), code(&body)),
        (400, Some("setup_code_invalid"))
    );
    let new = json!({"code": body_code(&s).await, "password": "brand new password"}).to_string();
    let (status, answer, headers) = s.page(Method::POST, "/v1/auth/setup", None, &new).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let fresh = browser_of(&answer, &headers);
    let (status, _, _) = s.page(Method::GET, "/v1/bots", Some(&old), "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = s.page(Method::GET, "/v1/bots", Some(&fresh), "").await;
    assert_eq!(status, StatusCode::OK);
}

async fn body_code(s: &Server) -> String {
    s.code().await
}

#[tokio::test]
async fn t40_a_cookie_and_a_token_are_not_mixed() {
    let s = serve().await;
    let who = s.sign_up().await;
    // A token that does not hold is refused, though the cookie would hold.
    let headers = [
        ("authorization", "Bearer nope"),
        ("cookie", who.cookie.as_str()),
    ];
    let (status, body, _) = s.raw(Method::GET, "/v1/bots", &headers, "").await;
    assert_eq!(
        (status.as_u16(), code(&body)),
        (401, Some("unauthenticated"))
    );
    // The cookie of a made-up session, and one under another name, are not read.
    for cookie in ["__Host-zuis_session=made-up", "zuis_session=made-up"] {
        let (status, body, _) = s
            .raw(Method::GET, "/v1/bots", &[ANON, ("cookie", cookie)], "")
            .await;
        assert_eq!(
            (status.as_u16(), code(&body)),
            (401, Some("unauthenticated")),
            "{cookie}"
        );
    }
    let value = who.cookie.replace("__Host-zuis_session", "zuis_session");
    let (status, _, _) = s
        .raw(
            Method::GET,
            "/v1/bots",
            &[ANON, ("cookie", value.as_str())],
            "",
        )
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the plain name is for the insecure opt-in"
    );
}

#[tokio::test]
async fn t40_the_log_is_read_newest_first_and_holds_no_password() {
    let s = serve().await;
    let who = s.sign_up().await;
    s.log_in("this is wrong!!").await;
    let (status, body, _) = s
        .page(Method::GET, "/v1/auth/log?limit=3", Some(&who), "")
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = body["items"].as_array().expect("items");
    assert_eq!(rows.len(), 3, "{body}");
    assert_eq!(rows[0]["action"], "POST /v1/auth/login");
    assert_eq!(
        (rows[0]["via"].as_str(), rows[0]["outcome"].as_str()),
        (Some("web-password"), Some("failed:401"))
    );
    // The first of the three: the setup that made the password.
    let (_, all, _) = s.raw(Method::GET, "/v1/auth/log", &[], "").await;
    let all = all["items"].as_array().expect("items");
    let setup = all
        .iter()
        .find(|r| r["action"] == "POST /v1/auth/setup")
        .expect("setup row");
    assert_eq!(
        (setup["via"].as_str(), setup["outcome"].as_str()),
        (Some("setup"), Some("ok"))
    );
    let text = all_text(all);
    for secret in [PASSWORD, "this is wrong!!", who.csrf.as_str()] {
        assert!(!text.contains(secret), "{secret} is in the log");
    }
    assert!(all[0]["at"].as_str().is_some_and(|t| t.ends_with('Z')));
    for query in ["limit=0", "limit=1001", "limit=x"] {
        let (status, _, _) = s
            .raw(Method::GET, &format!("/v1/auth/log?{query}"), &[], "")
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
}

fn all_text(rows: &[Value]) -> String {
    serde_json::to_string(rows).expect("json")
}

#[tokio::test]
async fn t40_the_events_socket_takes_the_cookie_with_an_origin_and_ends_with_the_session() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::{Error, client::IntoClientRequest};
    let s = serve().await;
    s.create("a").await;
    let who = s.sign_up().await;
    let url = format!("{}/v1/bots/a/events", s.url.replace("http", "ws"));
    let connect = |origin: Option<String>| {
        let mut request = url.clone().into_client_request().expect("request");
        request
            .headers_mut()
            .insert("cookie", who.cookie.parse().expect("cookie"));
        if let Some(origin) = origin {
            request
                .headers_mut()
                .insert("origin", origin.parse().expect("origin"));
        }
        tokio_tungstenite::connect_async(request)
    };
    // The cookie without an Origin, or with another one, is a page of another site.
    for origin in [None, Some("http://evil.example".to_owned())] {
        match connect(origin).await {
            Err(Error::Http(answer)) => assert_eq!(answer.status(), 403),
            other => panic!("{other:?}"),
        }
    }
    let (mut socket, _) = connect(Some(s.url.clone())).await.expect("open");
    let (status, _, _) = s
        .page(Method::POST, "/v1/auth/logout", Some(&who), "{}")
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let closed = tokio::time::timeout(Duration::from_secs(4), async {
        while let Some(Ok(message)) = socket.next().await {
            if message.is_close() {
                break;
            }
        }
    })
    .await;
    assert!(closed.is_ok(), "the socket stayed open");
}

#[tokio::test]
async fn t40_an_open_events_socket_does_not_count_as_use_of_the_session() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let s = serve().await;
    s.create("a").await;
    let who = s.sign_up().await;
    let cookie = who.cookie.split('=').nth(1).expect("value").to_owned();
    let db = s.store();
    let url = format!("{}/v1/bots/a/events", s.url.replace("http", "ws"));
    let mut request = url.into_client_request().expect("request");
    request
        .headers_mut()
        .insert("cookie", who.cookie.parse().expect("cookie"));
    request
        .headers_mut()
        .insert("origin", s.url.parse().expect("origin"));
    let (_socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("open");
    // The upgrade itself is a request. What follows is only the socket's looks.
    let long_ago = now() - 3600;
    zuis_store::auth::touch_session(&db, &cookie, long_ago)
        .await
        .expect("touch");
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let row = zuis_store::auth::session(&db, &cookie)
        .await
        .expect("read")
        .expect("still there");
    assert_eq!(row.last_used_at, long_ago);
}

// ---- the send log (@ref SERVER-6) ----

fn is_ts(ts: &str) -> bool {
    // 2026-12-25T10:00:00.000000000Z
    let b = ts.as_bytes();
    b.len() == 30
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'.'
        && b[29] == b'Z'
        && ts[20..29].bytes().all(|c| c.is_ascii_digit())
}

impl Server {
    async fn get(&self, path: &str) -> (StatusCode, Value) {
        let (status, body, _) = self.raw(Method::GET, path, &[], "").await;
        (status, body)
    }

    async fn logs(&self, query: &str) -> Value {
        let (status, body) = self.get(&format!("/v1/logs?{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body}");
        body
    }

    async fn say(&self, bot: &str, text: &str, from_bot: Option<&str>) -> (StatusCode, Value) {
        let body = match from_bot {
            Some(from) => json!({"text": text, "from_bot": from}),
            None => json!({"text": text}),
        };
        let json = [("content-type", "application/json")];
        let (status, body, _) = self
            .raw(
                Method::POST,
                &format!("/v1/bots/{bot}/messages"),
                &json,
                &body.to_string(),
            )
            .await;
        (status, body)
    }

    /// A started bot that is ready for a message.
    async fn ready(&self, name: &str) {
        self.create(name).await;
        self.start(name).await;
        self.engine.set(vec![agent(StateHint::Idle)]);
        self.engine.forget();
    }
}

fn texts(page: &Value) -> Vec<String> {
    page["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["text"].as_str().expect("text").to_owned())
        .collect()
}

#[tokio::test]
async fn a_send_over_http_is_one_row_with_every_column() {
    let s = serve().await;
    s.ready("a").await;
    let (status, sent) = s.say("a", "he\u{1b}llo <Sender>", Some("zed")).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    let page = s.logs("").await;
    let epoch = page["epoch"].as_str().expect("epoch");
    assert_eq!(epoch.len(), 36);
    assert_eq!(page["has_more"], false);
    let entry = &page["entries"][0];
    assert_eq!(page["entries"].as_array().expect("entries").len(), 1);
    assert_eq!(entry["id"], 1);
    assert!(is_ts(entry["ts"].as_str().expect("ts")), "{entry}");
    // The client file of zuisd: the way `client-local`, the client `local`.
    assert_eq!(entry["via"], "client-local");
    assert_eq!(entry["actor"], "local");
    assert_eq!(entry["from_bot"], "zed");
    assert_eq!(entry["bot"], "a");
    // Cleaned, and without the tag or the escape.
    assert_eq!(entry["text"], "hello <Sender>");
    assert_eq!(entry["state"], "delivered");
    assert_eq!(entry["error"], Value::Null);
    assert_eq!(page["next"], "1");
    assert_eq!(
        s.engine.script().submitted,
        ["<sender>zed</sender>\nhello &lt;Sender>"]
    );

    // Without from_bot: null, and no tag.
    s.say("a", "plain", None).await;
    let page = s.logs("").await;
    assert_eq!(page["entries"][1]["from_bot"], Value::Null);
    assert_eq!(s.engine.script().submitted[1], "plain");
}

#[tokio::test]
async fn a_failed_send_is_a_row_with_the_error_and_a_refused_one_is_not() {
    let s = serve().await;
    s.ready("a").await;
    s.create("idle").await;
    // Refused before step 2: no bot, not started, empty, too large.
    for (bot, text, code) in [
        ("ghost", "hi", "bot_not_found"),
        ("idle", "hi", "bot_not_started"),
        ("a", "", "invalid_request"),
    ] {
        let (_, body) = s.say(bot, text, None).await;
        assert_eq!(body["error"]["code"], code);
    }
    let big = "x".repeat(33 * 1024);
    let (_, body) = s.say("a", &big, None).await;
    assert_eq!(body["error"]["code"], "message_too_large");
    assert_eq!(s.logs("").await["entries"], json!([]));
    // After it.
    s.engine.set(vec![agent(StateHint::Working)]);
    let (status, body) = s.say("a", "busy", None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let entry = s.logs("").await["entries"][0].clone();
    assert_eq!(entry["state"], "failed");
    assert_eq!(entry["error"], "bot_working");
    assert_eq!(entry["text"], "busy");
    assert_eq!(entry["id"], 1, "the refusals took no id");
}

#[tokio::test]
async fn from_bot_must_be_a_bot_name_and_need_not_be_a_bot() {
    let s = serve().await;
    s.ready("a").await;
    for bad in ["", "Zed", "z ed", "9lives", "zed!", &"x".repeat(33), "z\n"] {
        let (status, body) = s.say("a", "hi", Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad:?}");
        assert_eq!(body["error"]["code"], "invalid_request", "{bad:?}");
    }
    let body = json!({"text": "hi", "from_bot": null}).to_string();
    let json = [("content-type", "application/json")];
    let (status, _, _) = s
        .raw(Method::POST, "/v1/bots/a/messages", &json, &body)
        .await;
    assert_eq!(status, StatusCode::OK, "null is none");
    assert!(s.engine.script().submitted.len() == 1);
    // Nothing for the refused ones.
    assert_eq!(s.logs("").await["entries"].as_array().expect("e").len(), 1);
    // A name nobody has, and the longest one.
    let longest = "z".repeat(32);
    for ok in ["nobody", longest.as_str()] {
        let (status, body) = s.say("a", "hi", Some(ok)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    assert_eq!(
        s.logs("from_bot=nobody").await["entries"][0]["from_bot"],
        "nobody"
    );
}

#[tokio::test]
async fn a_start_with_a_message_takes_from_bot_and_writes_a_row() {
    let s = serve().await;
    s.create("a").await;
    s.engine.play([vec![], vec![agent(StateHint::Idle)]]);
    let json = [("content-type", "application/json")];
    let bad = json!({"message": "go", "from_bot": "NO"}).to_string();
    let (status, body, _) = s.raw(Method::POST, "/v1/bots/a/start", &json, &bad).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(s.engine.script().specs.is_empty(), "nothing was started");
    let ok = json!({"message": "go", "from_bot": "zed"}).to_string();
    let (status, body, _) = s.raw(Method::POST, "/v1/bots/a/start", &json, &ok).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let entry = s.logs("").await["entries"][0].clone();
    assert_eq!(
        (
            entry["bot"].as_str(),
            entry["from_bot"].as_str(),
            entry["text"].as_str()
        ),
        (Some("a"), Some("zed"), Some("go"))
    );
    assert_eq!(entry["state"], "delivered");
    assert_eq!(s.engine.script().submitted, ["<sender>zed</sender>\ngo"]);
}

#[tokio::test]
async fn pages_go_both_ways_and_next_continues_where_the_last_page_ended() {
    let s = serve().await;
    s.ready("a").await;
    for i in 1..=7 {
        s.say("a", &format!("m{i}"), None).await;
    }
    // Neither cursor, and `before=latest`, are the newest page.
    for query in ["limit=3", "limit=3&before=latest"] {
        let page = s.logs(query).await;
        assert_eq!(texts(&page), ["m5", "m6", "m7"], "{query}");
        assert_eq!(page["has_more"], true);
        assert_eq!(page["next"], "7");
    }
    // Back in time, ascending in every page.
    let page = s.logs("limit=3&before=5").await;
    assert_eq!(texts(&page), ["m2", "m3", "m4"]);
    assert_eq!(page["has_more"], true);
    let page = s.logs("limit=3&before=2").await;
    assert_eq!(texts(&page), ["m1"]);
    assert_eq!(page["has_more"], false);
    // Forward from the start, by `next`.
    let mut cursor = "0".to_owned();
    let mut got = Vec::new();
    loop {
        let page = s.logs(&format!("limit=3&after={cursor}")).await;
        got.extend(texts(&page));
        cursor = page["next"].as_str().expect("next").to_owned();
        if page["has_more"] == false {
            break;
        }
    }
    assert_eq!(got, ["m1", "m2", "m3", "m4", "m5", "m6", "m7"]);
    // Empty pages have a next, and it still works once a row comes.
    let page = s.logs(&format!("after={cursor}")).await;
    assert_eq!(
        (texts(&page).len(), page["has_more"].clone()),
        (0, json!(false))
    );
    assert_eq!(page["next"], cursor.as_str());
    s.say("a", "m8", None).await;
    assert_eq!(texts(&s.logs(&format!("after={cursor}")).await), ["m8"]);
    // The default is 50 rows; the limit is 1 to 1000.
    assert_eq!(texts(&s.logs("").await).len(), 8);
    assert_eq!(texts(&s.logs("limit=1").await), ["m8"]);
    // A gap: the ids of rows that were removed by hand are not given again.
    s.db.batch(vec![Stmt::new("DELETE FROM logs WHERE id IN (2, 3)")])
        .await
        .expect("delete");
    let page = s.logs("after=1&limit=2").await;
    assert_eq!(texts(&page), ["m4", "m5"]);
    assert_eq!(page["entries"][0]["id"], 4);
}

#[tokio::test]
async fn a_default_page_is_50_rows_and_a_limit_of_1000_is_the_most() {
    let s = serve().await;
    s.ready("a").await;
    for i in 0..51 {
        s.db.batch(vec![
            Stmt::new(
                "INSERT INTO logs (ts, via, bot, text, state) VALUES (?, 'none', 'a', ?, 'delivered')",
            )
            .bind(format!("2026-12-25T10:00:00.{i:09}Z"))
            .bind(format!("r{i}")),
        ])
        .await
        .expect("row");
    }
    let page = s.logs("").await;
    assert_eq!(texts(&page).len(), 50);
    assert_eq!(page["has_more"], true);
    assert_eq!(texts(&s.logs("limit=1000").await).len(), 51);
    assert_eq!(texts(&s.logs("limit=1").await).len(), 1);
}

#[tokio::test]
async fn a_wrong_epoch_is_409_with_the_one_there_is_and_the_right_one_reads() {
    let s = serve().await;
    s.ready("a").await;
    let epoch = s.logs("").await["epoch"]
        .as_str()
        .expect("epoch")
        .to_owned();
    let (status, body) = s
        .get("/v1/logs?epoch=00000000-0000-4000-8000-000000000000")
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "logs_reset");
    assert_eq!(body["error"]["detail"], epoch.as_str());
    assert_eq!(body["error"]["retry_safe"], false);
    for query in [
        "after=1&epoch=x",
        "before=latest&epoch=x",
        "before=3&epoch=x",
    ] {
        let (status, body) = s.get(&format!("/v1/logs?{query}")).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::CONFLICT, Some("logs_reset")),
            "{query}"
        );
    }
    let page = s.logs(&format!("epoch={epoch}")).await;
    assert_eq!(page["epoch"], epoch.as_str());
    // A reset: the table of the epoch is changed, as a restore would.
    s.db.batch(vec![Stmt::new("UPDATE logs_epoch SET epoch = 'another'")])
        .await
        .expect("reset");
    let (status, body) = s.get(&format!("/v1/logs?epoch={epoch}")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["detail"], "another");
}

#[tokio::test]
async fn bad_queries_are_invalid_request() {
    let s = serve().await;
    s.ready("a").await;
    for query in [
        "after=1&before=2",
        "after=1&before=latest",
        "after=x",
        "after=-1",
        "before=x",
        "before=0",
        "before=-3",
        "limit=0",
        "limit=1001",
        "limit=x",
        "limit=-1",
        "sender=",
        "sender=robot",
        "sender=person,",
        "sender=,bot",
        "sender=person,robot",
        "sender=Person",
        "since=yesterday",
        "until=2026-12-25",
        "since=2026-12-25T10:00:00",
    ] {
        let (status, body) = s.get(&format!("/v1/logs?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "invalid_request", "{query}");
    }
    // The reading needs a credential like the rest.
    let (status, _, _) = s.raw(Method::GET, "/v1/logs", &[ANON], "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let json = [("content-type", "application/json")];
    let (status, _, _) = s.raw(Method::POST, "/v1/logs", &json, "{}").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn every_filter_works_over_http() {
    let s = serve().await;
    s.ready("a").await;
    s.ready("b").await;
    s.say("a", "Deploy now", Some("zed")).await; // 1
    s.say("a", "plain one", None).await; // 2
    s.say("b", "plain two 100%", None).await; // 3
    s.say("b", "from amy", Some("amy")).await; // 4
    s.engine.set(vec![agent(StateHint::Blocked)]);
    s.say("b", "stuck", Some("zed")).await; // 5, failed
    let ids = |page: &Value| -> Vec<i64> {
        page["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .map(|e| e["id"].as_i64().expect("id"))
            .collect()
    };
    assert_eq!(ids(&s.logs("bot=b").await), [3, 4, 5]);
    assert_eq!(ids(&s.logs("from_bot=zed").await), [1, 5]);
    assert_eq!(ids(&s.logs("state=failed").await), [5]);
    assert_eq!(ids(&s.logs("state=delivered&bot=a").await), [1, 2]);
    // This server is the browser or the client: here, a client of the program kind.
    assert_eq!(ids(&s.logs("sender=program").await), [2, 3]);
    assert_eq!(ids(&s.logs("sender=bot").await), [1, 4, 5]);
    assert_eq!(ids(&s.logs("sender=person").await), Vec::<i64>::new());
    assert_eq!(ids(&s.logs("sender=program,bot").await), [1, 2, 3, 4, 5]);
    assert_eq!(ids(&s.logs("sender=person,bot").await), [1, 4, 5]);
    assert_eq!(ids(&s.logs("q=DEPLOY").await), [1]);
    assert_eq!(ids(&s.logs("q=100%25").await), [3]);
    assert_eq!(ids(&s.logs("q=%25").await), [3]);
    // The times: the second row's own time is `since`, and `until` leaves it out.
    let all = s.logs("").await;
    let ts = |n: usize| all["entries"][n]["ts"].as_str().expect("ts").to_owned();
    let enc = |t: String| t.replace(':', "%3A");
    assert_eq!(
        ids(&s.logs(&format!("since={}", enc(ts(1)))).await),
        [2, 3, 4, 5]
    );
    assert_eq!(ids(&s.logs(&format!("until={}", enc(ts(1)))).await), [1]);
    // An offset is read as the instant it is.
    assert_eq!(
        ids(&s.logs("since=2999-01-01T00%3A00%3A00%2B07%3A00").await),
        Vec::<i64>::new()
    );
    assert_eq!(
        ids(&s.logs("until=2999-01-01T00%3A00%3A00%2B07%3A00").await).len(),
        5
    );
}

#[tokio::test]
async fn a_row_of_a_state_this_zuisd_does_not_know_is_skipped_and_said_once() {
    let s = serve().await;
    s.ready("a").await;
    s.say("a", "one", None).await;
    let row = |state: &str, text: &str| {
        Stmt::new("INSERT INTO logs (ts, via, bot, text, state) VALUES ('2026-12-25T10:00:00.000000000Z', 'none', 'a', ?, ?)")
            .bind(text.to_owned())
            .bind(state.to_owned())
    };
    s.db.batch(vec![
        row("sleeping", "x"),
        row("queued", "q"),
        row("cancelled", "c"),
        row("sleeping", "y"),
    ])
    .await
    .expect("rows");
    s.say("a", "two", None).await;
    let page = s.logs("").await;
    assert_eq!(texts(&page), ["one", "c", "two"]);
    // The skipped rows are passed: the cursor is at the end.
    assert_eq!(page["next"], "6");
    s.logs("").await;
    s.logs("sender=program").await;
    let said = s.said.lock().expect("said").clone();
    assert_eq!(said.len(), 2, "once for each state: {said:?}");
    assert!(said[0].contains("sleeping"), "{said:?}");
    // A reader at the end of a page of unknown rows only still moves on.
    let page = s.logs("after=1&limit=1").await;
    assert_eq!(texts(&page), Vec::<String>::new());
    assert_eq!(page["next"], "2");
}

#[tokio::test]
async fn a_log_that_cannot_be_written_does_not_stop_the_delivery() {
    let s = serve().await;
    s.ready("a").await;
    s.db.batch(vec![Stmt::new("DROP TABLE logs")])
        .await
        .expect("drop");
    let (status, body) = s.say("a", "still sent", Some("zed")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "delivered");
    assert_eq!(
        s.engine.script().submitted,
        ["<sender>zed</sender>\nstill sent"]
    );
    let said = s.said.lock().expect("said").clone();
    assert!(
        said.iter().any(|l| l.contains("cannot write the send log")),
        "{said:?}"
    );
}

#[tokio::test]
async fn zuisd_warns_once_per_insert_while_the_database_is_over_the_size() {
    let dir = tempfile::tempdir().expect("dir");
    // 1 byte: always over. A second server with 0 (off) and one far above are silent.
    let over = serve_all(dir, None, None, 1).await;
    over.ready("a").await;
    for i in 0..3 {
        over.say("a", &format!("m{i}"), None).await;
        let said = over.said.lock().expect("said").clone();
        assert_eq!(said.len(), i + 1, "one line per insert: {said:?}");
    }
    let said = over.said.lock().expect("said").clone();
    let line = &said[0];
    assert!(
        line.contains("ZUIS_LOGS_WARN_SIZE") && line.contains(" 1 bytes"),
        "{line}"
    );
    assert!(line.contains("zuis.db is "), "{line}");
    // A refused message writes no row, so says nothing.
    over.say("a", "", None).await;
    assert_eq!(over.said.lock().expect("said").len(), 3);
    // Nothing was deleted.
    assert_eq!(texts(&over.logs("").await).len(), 3);

    for warn_size in [0, 1 << 30] {
        let quiet = serve_all(tempfile::tempdir().expect("dir"), None, None, warn_size).await;
        quiet.ready("a").await;
        for _ in 0..3 {
            quiet.say("a", "m", None).await;
        }
        assert!(quiet.said.lock().expect("said").is_empty(), "{warn_size}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sends_from_many_bots_at_once_are_readable_in_the_order_of_their_ids() {
    let s = serve().await;
    for bot in ["a", "b", "c", "d"] {
        s.ready(bot).await;
    }
    s.engine.set(vec![agent(StateHint::Idle)]);
    let s = Arc::new(s);
    let senders: Vec<_> = ["a", "b", "c", "d"]
        .into_iter()
        .map(|bot| {
            let s = Arc::clone(&s);
            tokio::spawn(async move {
                for i in 0..10 {
                    let (status, _) = s.say(bot, &format!("{bot}{i}"), None).await;
                    assert_eq!(status, StatusCode::OK);
                }
            })
        })
        .collect();
    // A reader that only passes `after`, at the same time.
    let reader = {
        let s = Arc::clone(&s);
        tokio::spawn(async move {
            let (mut cursor, mut seen) = ("0".to_owned(), Vec::new());
            while seen.len() < 40 {
                let page = s.logs(&format!("limit=6&after={cursor}")).await;
                for e in page["entries"].as_array().expect("entries") {
                    seen.push((
                        e["id"].as_i64().expect("id"),
                        e["text"].as_str().expect("t").to_owned(),
                    ));
                }
                cursor = page["next"].as_str().expect("next").to_owned();
            }
            seen
        })
    };
    for sender in senders {
        sender.await.expect("sender");
    }
    let seen = reader.await.expect("reader");
    assert_eq!(
        seen.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        (1..=40).collect::<Vec<i64>>()
    );
    // Each bot's messages are in the order they were sent.
    for bot in ["a", "b", "c", "d"] {
        let mine: Vec<_> = seen
            .iter()
            .filter(|(_, t)| t.starts_with(bot))
            .map(|(_, t)| t.clone())
            .collect();
        assert_eq!(
            mine,
            (0..10).map(|i| format!("{bot}{i}")).collect::<Vec<_>>()
        );
    }
}

impl Server {
    /// `a` is started and busy, so what is sent to it waits.
    async fn busy(&self) {
        self.ready("a").await;
        self.engine.set(vec![agent(StateHint::Working)]);
    }

    /// A page of the log in which each waiting message says what it waits for.
    async fn seen(&self) -> Value {
        let seen = async {
            loop {
                let page = self.logs("").await;
                let queued = page["queued"].as_array().expect("queued");
                if queued.iter().all(|m| !m["reason"].is_null()) {
                    break page;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        let seen = tokio::time::timeout(Duration::from_secs(10), seen);
        seen.await.expect("no look")
    }

    async fn queue(&self) -> Value {
        let (status, body) = self.get("/v1/bots/a/queue").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// The text and place of each message, in order.
    async fn places(&self) -> Vec<(String, i64)> {
        self.queue().await["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|m| {
                let text = m["text"].as_str().expect("text").to_owned();
                (text, m["position"].as_i64().expect("place"))
            })
            .collect()
    }
}

#[tokio::test]
async fn the_queue_is_listed_moved_and_deleted() {
    let s = serve_queued().await;
    s.busy().await;
    let mut ids = Vec::new();
    for (text, from) in [("one", None), ("two", Some("b")), ("three", None)] {
        let (status, body) = s.say("a", text, from).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["outcome"], "queued");
        ids.push(body["queue_id"].as_i64().expect("queue id"));
    }
    let queue = s.queue().await;
    assert_eq!(queue["bot"], "a");
    assert_eq!(queue["reason"], "working");
    assert_eq!(queue["messages"][1]["from_bot"], "b");
    assert_eq!(queue["messages"][1]["mode"], "queue");
    assert_eq!(queue["messages"][1]["state"], "waiting");
    let bot = s.client.bot("a").await.expect("bot");
    assert_eq!(bot.waiting, 3);
    let listed = s.client.bots(None, None, None).await.expect("list");
    assert_eq!(listed.items[0].waiting, 3);

    // Waiting messages are in the log, without a row. What they wait for is
    // there from the worker's first look on.
    let page = s.seen().await;
    assert_eq!(page["entries"], json!([]));
    let queued = page["queued"].as_array().expect("queued");
    assert_eq!(queued.len(), 3);
    assert_eq!(queued[2]["queue_id"], ids[2]);
    assert_eq!(queued[2]["position"], 3);
    assert_eq!(queued[2]["reason"], "working");
    for (query, count) in [
        ("state=queued", 3),
        ("state=delivered", 0),
        ("bot=a", 3),
        ("bot=b", 0),
        ("from_bot=b", 1),
        ("sender=bot", 1),
        ("q=TW", 1),
        ("limit=2", 2),
        ("since=2000-01-01T00:00:00Z", 3),
        ("until=2000-01-01T00:00:00Z", 0),
    ] {
        let page = s.logs(query).await;
        let queued = page["queued"].as_array().expect("queued");
        assert_eq!(queued.len(), count, "{query}");
    }

    let moved = s.client.move_queued("a", ids[2], Some(ids[0]));
    let moved = moved.await.expect("move");
    assert_eq!(moved.messages[0].text, "three");
    s.client.move_queued("a", ids[2], None).await.expect("move");
    let places = [("one", 1), ("two", 2), ("three", 3)];
    let places = places.map(|(t, p)| (t.to_owned(), p));
    assert_eq!(s.places().await, places);

    s.client.delete_queued("a", Some(ids[1])).await.expect("rm");
    assert_eq!(s.places().await.len(), 2);
    let gone = s.client.delete_queued("a", Some(ids[1])).await;
    assert_eq!(api_error(gone), (409, "queue_item_gone".into()));
    let gone = s.client.move_queued("a", ids[0], Some(ids[1])).await;
    assert_eq!(api_error(gone), (409, "queue_item_gone".into()));
    let none = s.client.queue("ghost").await;
    assert_eq!(api_error(none), (404, "bot_not_found".into()));

    s.client.delete_queued("a", None).await.expect("all");
    assert_eq!(s.places().await, []);
    let page = s.logs("").await;
    assert_eq!(page["queued"], json!([]));
    let rows = page["entries"].as_array().expect("rows");
    assert_eq!(rows.len(), 3);
    for row in rows {
        assert_eq!(row["state"], "cancelled");
        assert_eq!(row["error"], "deleted");
        assert_eq!(row["mode"], "queue");
        assert!(ids.contains(&row["queue_id"].as_i64().expect("queue id")));
        assert!(row["queued_at"].is_string());
    }
    assert!(s.engine.script().submitted.is_empty());
}

#[tokio::test]
async fn a_message_typed_at_once_says_its_mode_in_the_log() {
    let s = serve_queued().await;
    s.ready("a").await;
    let (_, body) = s.say("a", "hello", None).await;
    assert_eq!(body["outcome"], "delivered", "{body}");
    let row = s.logs("").await["entries"][0].clone();
    assert_eq!(row["mode"], "queue");
    assert_eq!(row["queue_id"], Value::Null);
}

#[tokio::test]
async fn events_tell_of_a_changed_queue() {
    let s = serve_queued().await;
    s.busy().await;
    let mut socket = listen(&s, "a", Some(&s.url)).await.expect("socket");
    assert_eq!(heard(&mut socket).await, None);
    let told = Some(r#"{"channel":"queue"}"#);
    let (_, body) = s.say("a", "one", None).await;
    assert_eq!(heard(&mut socket).await.as_deref(), told);
    assert_eq!(heard(&mut socket).await, None, "told once");
    let id = body["queue_id"].as_i64();
    s.client.delete_queued("a", id).await.expect("rm");
    assert_eq!(heard(&mut socket).await.as_deref(), told);
}

#[tokio::test]
async fn a_send_of_a_runner_takes_the_mode_and_says_queued() {
    let s = serve_queued().await;
    for name in ["alice", "bob"] {
        s.create(name).await;
        s.start(name).await;
    }
    s.engine.set(vec![agent(StateHint::Working)]);
    let from = BotName::new("alice").expect("name");
    let send = |mode: Option<&str>| {
        let request = SendReq {
            to: "bob".into(),
            text: "hello".into(),
            mode: mode.map(str::to_owned),
        };
        RunnerSends::send(&*s.app, &from, request)
    };
    let answer = send(Some("soon")).await;
    assert_eq!(answer.status, 400, "{}", answer.body);
    // Every mode, and without one the receiver's default (@ref SERVER-11).
    for mode in [None, Some("queue"), Some("steer")] {
        let answer = send(mode).await;
        assert_eq!(answer.status, 200, "{mode:?}: {}", answer.body);
        assert_eq!(answer.body["outcome"], "queued", "{mode:?}");
    }
    // Taken as asked, not read as the default.
    let answer = send(Some("now")).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(answer.body["mode"], "now", "{}", answer.body);
}

// The row names the bot of the connection.
// @proves send-socket.sender-from-connection
#[tokio::test]
async fn an_interrupt_of_a_runner_is_asked_by_its_bot_and_audited() {
    let s = serve_queued().await;
    for name in ["alice", "bob"] {
        s.create(name).await;
        s.start(name).await;
    }
    s.engine.set(vec![agent(StateHint::Idle)]);
    let from = BotName::new("alice").expect("name");
    let interrupt = |to: &str| {
        let request = InterruptReq { to: to.into() };
        RunnerSends::interrupt(&*s.app, &from, request)
    };
    let answer = interrupt("bob").await;
    assert_eq!(answer.status, 204, "{}", answer.body);
    let answer = interrupt("nobody").await;
    assert_eq!(answer.status, 404, "{}", answer.body);
    assert_eq!(answer.body["error"]["code"], "bot_not_found");
    let answer = interrupt("a/b").await;
    assert_eq!(answer.status, 400, "{}", answer.body);

    let (_, log, _) = s.raw(Method::GET, "/v1/auth/log", &[], "").await;
    let rows: Vec<_> = log["items"]
        .as_array()
        .expect("rows")
        .iter()
        .filter(|row| row["via"] == "runner")
        .map(|row| {
            let of = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
            (of("actor"), of("action"), of("target"), of("outcome"))
        })
        .collect();
    let row = |target: &str, outcome: &str| {
        (
            "alice".to_owned(),
            "POST /v1/bots/{name}/interrupt (from alice)".to_owned(),
            target.to_owned(),
            outcome.to_owned(),
        )
    };
    // The newest first.
    assert_eq!(
        rows,
        [
            row("a/b", "failed:400"),
            row("nobody", "failed:404"),
            row("bob", "ok")
        ]
    );
}

#[tokio::test]
async fn the_log_answers_when_no_agent_does() {
    let s = serve_queued().await;
    for name in ["a", "b"] {
        s.ready(name).await;
    }
    s.engine.set(vec![agent(StateHint::Working)]);
    for name in ["a", "b"] {
        let (_, body) = s.say(name, "later", None).await;
        assert_eq!(body["outcome"], "queued", "{body}");
    }
    // Each worker has had its look.
    let seen = s.seen().await;
    assert_eq!(seen["queued"].as_array().expect("queued").len(), 2);

    s.engine.script().find_delay = Duration::from_secs(3600);
    let read = tokio::time::timeout(Duration::from_secs(2), s.logs(""));
    let page = read.await.expect("the log waits for an agent");
    let queued = page["queued"].as_array().expect("queued");
    assert_eq!(queued.len(), 2);
    for message in queued {
        assert_eq!(message["reason"], "working");
        assert_eq!(message["position"], 1);
    }
}

#[tokio::test]
async fn a_message_that_has_its_row_in_the_page_is_not_listed_as_waiting() {
    let s = serve_queued().await;
    s.busy().await;
    let mut ids = Vec::new();
    for text in ["one", "two"] {
        let (_, body) = s.say("a", text, None).await;
        ids.push(body["queue_id"].as_i64().expect("queue id"));
    }
    // As when it left the queue between the two reads.
    let row = Stmt::new("INSERT INTO logs (ts, via, bot, text, state, queue_id) VALUES ('2026-12-25T10:00:00.000000000Z', 'none', 'a', 'one', 'delivered', ?)")
        .bind(ids[0]);
    s.db.batch(vec![row]).await.expect("row");
    let page = s.logs("").await;
    let queued = page["queued"].as_array().expect("queued");
    assert_eq!(queued.len(), 1, "{page}");
    assert_eq!(queued[0]["queue_id"], ids[1]);
    assert_eq!(queued[0]["position"], 2);
}

#[tokio::test]
async fn a_steer_over_http_says_its_mode_and_the_audit_row_names_it() {
    let s = serve_queued().await;
    s.busy().await;
    let bot = s.client.bot("a").await.expect("bot");
    assert_eq!(bot.while_working.as_deref(), Some("queue"));
    assert_eq!(bot.can_steer, Some(true));
    let listed = s.client.bots(None, None, None).await.expect("list");
    assert_eq!(listed.items[0].can_steer, Some(true));

    let json = [("content-type", "application/json")];
    let send = async |mode: &str| {
        let body = json!({"text": "hello", "mode": mode}).to_string();
        let path = "/v1/bots/a/messages";
        let (status, body, _) = s.raw(Method::POST, path, &json, &body).await;
        (status, body)
    };
    // No composer on the screen: it waits, and was not a steer.
    let (_, body) = send("steer").await;
    assert_eq!(
        (&body["outcome"], &body["mode"]),
        (&json!("queued"), &json!("queue"))
    );
    s.engine.script().screen =
        Some(include_str!("../../zuis-claude/tests/screens/working.ansi").into());
    let (_, body) = send("steer").await;
    assert_eq!(
        (&body["outcome"], &body["mode"]),
        (&json!("delivered"), &json!("steer"))
    );
    assert_eq!(s.logs("").await["entries"][0]["mode"], "steer");
    let (status, body) = send("later").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    s.engine.script().screen = None;
    s.engine.set(vec![agent(StateHint::Idle)]);
    let (_, body) = send("now").await;
    assert_eq!(body["mode"], "now", "{body}");

    let audit = s.client.audit_log(Some(3)).await.expect("audit");
    let actions: Vec<&str> = audit.items.iter().map(|e| e.action.as_str()).collect();
    let send = "POST /v1/bots/{name}/messages";
    assert_eq!(
        actions,
        [
            format!("{send} (now)"),
            send.to_owned(),
            format!("{send} (steer)")
        ]
    );
}

// @ref SERVER-11
#[tokio::test]
async fn an_interrupt_may_name_the_bot_that_asks_and_the_audit_row_says_it() {
    let s = serve_queued().await;
    s.busy().await;
    let path = "/v1/bots/a/interrupt";
    // Without a body, as before.
    let json = [("content-type", "application/json")];
    let (status, body, _) = s.raw(Method::POST, path, &json, "").await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    s.client
        .interrupt("a", Some("zed"))
        .await
        .expect("interrupt");
    let bad = s.client.interrupt("a", Some("BAD")).await;
    bad.expect_err("not a name");

    let audit = s.client.audit_log(Some(3)).await.expect("audit");
    let actions: Vec<&str> = audit.items.iter().map(|e| e.action.as_str()).collect();
    let interrupt = "POST /v1/bots/{name}/interrupt";
    assert_eq!(
        actions,
        [
            interrupt.to_owned(),
            format!("{interrupt} (from zed)"),
            interrupt.to_owned()
        ]
    );
}

#[tokio::test]
async fn a_bot_gives_the_time_its_last_start_began() {
    let s = serve().await;
    s.create("alice").await;
    let started_at = async || {
        let (status, bot, _) = s.raw(Method::GET, "/v1/bots/alice", &[], "").await;
        assert_eq!(status, StatusCode::OK, "{bot}");
        bot["started_at"].clone()
    };
    assert_eq!(started_at().await, Value::Null);
    s.start("alice").await;
    let first = started_at().await;
    assert!(first.is_string(), "{first}");
    // Asked again, the same.
    assert_eq!(started_at().await, first);
}
