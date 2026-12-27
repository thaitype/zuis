//! The engine against a socket server that answers from fixtures.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use zuis_core::terminal::{
    BotLabel, EngineError, SessionRef, SessionSpec, StateHint, TerminalEngine,
};
use zuis_core::{Input, Key, PaneSize, ScreenRequest};
use zuis_herdr::{HerdrConfig, HerdrEngine};

#[derive(Clone)]
enum Reply {
    Line(String),
    /// Reads the request, then closes.
    Close,
    Silent,
}

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).expect("fixture");
    serde_json::from_str(&text).expect("json")
}

fn line(value: Value) -> Reply {
    Reply::Line(value.to_string())
}

struct Server {
    requests: Arc<Mutex<Vec<Value>>>,
    replies: Arc<Mutex<HashMap<String, Reply>>>,
    socket: PathBuf,
    _dir: tempfile::TempDir,
}

impl Server {
    fn start() -> Self {
        // Under /tmp: a socket path may only be about 100 bytes long.
        let dir = tempfile::tempdir_in("/tmp").expect("dir");
        let socket = dir.path().join("s.sock");
        let listener = UnixListener::bind(&socket).expect("bind");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let replies = Arc::new(Mutex::new(HashMap::new()));
        let (seen, answers) = (Arc::clone(&requests), Arc::clone(&replies));
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.expect("stream");
                let mut request = String::new();
                BufReader::new(&stream)
                    .read_line(&mut request)
                    .expect("request");
                let request: Value = serde_json::from_str(&request).expect("json");
                let method = request["method"].as_str().expect("method").to_owned();
                seen.lock().expect("lock").push(request);
                let reply = answers.lock().expect("lock").get(&method).cloned();
                match reply.unwrap_or(Reply::Close) {
                    Reply::Line(text) => {
                        writeln!(stream, "{text}").expect("reply");
                    }
                    Reply::Close => {}
                    Reply::Silent => {
                        thread::spawn(move || {
                            thread::sleep(Duration::from_secs(5));
                            drop(stream);
                        });
                    }
                }
            }
        });
        Self {
            requests,
            replies,
            socket,
            _dir: dir,
        }
    }

    fn on(&self, method: &str, reply: Reply) {
        self.replies
            .lock()
            .expect("lock")
            .insert(method.into(), reply);
    }

    fn engine(&self) -> HerdrEngine {
        let config = HerdrConfig::socket(self.socket.clone());
        HerdrEngine::new(
            config
                .with_timeout(Duration::from_millis(300))
                .with_shell_wait(Duration::from_millis(300)),
        )
    }

    fn params(&self) -> Vec<(String, Value)> {
        self.requests
            .lock()
            .expect("lock")
            .iter()
            .map(|r| {
                (
                    r["method"].as_str().expect("method").to_owned(),
                    r["params"].clone(),
                )
            })
            .collect()
    }
}

fn pane() -> SessionRef {
    SessionRef("w1:p1".into())
}

fn label() -> BotLabel {
    BotLabel("zuis-a-0a1b2c3d".into())
}

#[tokio::test]
async fn t13_find_reads_the_captured_answers() {
    let server = Server::start();
    server.on("ping", line(fixture("ping")));
    server.on("pane.list", line(fixture("pane_list")));
    server.on("pane.get", line(fixture("pane_get")));
    server.on("pane.process_info", line(fixture("process_info")));
    let engine = server.engine();
    assert_eq!(engine.check().await.expect("ping").version, "0.9.5");

    let found = engine.find(&label()).await.expect("find");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].session, pane());
    assert_eq!(found[0].foreground, ["claude"]);
    assert_eq!(found[0].agent.as_deref(), Some("claude"));
    assert_eq!(found[0].hint, StateHint::Idle);

    let other = BotLabel("zuis-a-0a1b2c3".into());
    assert!(engine.find(&other).await.expect("find").is_empty());

    let mut gone = fixture("pane_get");
    for (status, hint) in [
        ("done", StateHint::Idle),
        ("working", StateHint::Working),
        ("blocked", StateHint::Blocked),
        ("sleeping", StateHint::Unknown),
    ] {
        gone["result"]["pane"]["agent_status"] = json!(status);
        gone["result"]["pane"]["new_field"] = json!({ "x": 1 });
        server.on("pane.get", line(gone.clone()));
        assert_eq!(engine.find(&label()).await.expect(status)[0].hint, hint);
    }
    server.on("pane.get", line(fixture("pane_not_found")));
    assert!(engine.find(&label()).await.expect("gone").is_empty());
}

#[tokio::test]
async fn t13_each_failure_has_its_own_error() {
    let server = Server::start();
    let engine = server.engine();
    let submit = || async { engine.submit(&pane(), "hi").await.expect_err("error") };

    server.on("pane.send_input", line(fixture("pane_not_found")));
    assert_eq!(submit().await, EngineError::NotFound);
    server.on("pane.send_input", line(fixture("invalid_key")));
    let EngineError::Rejected { code, message } = submit().await else {
        panic!("not rejected");
    };
    assert_eq!(code, "invalid_key");
    assert!(message.contains("C-d"));
    server.on("pane.send_input", Reply::Close);
    assert_eq!(submit().await, EngineError::Lost);
    server.on("pane.send_input", Reply::Line("{\"id\":".into()));
    assert_eq!(submit().await, EngineError::Lost);
    server.on("pane.send_input", Reply::Silent);
    assert_eq!(submit().await, EngineError::Timeout);

    let nobody = HerdrEngine::new(HerdrConfig::socket("/nonexistent/s.sock".into()));
    let error = nobody.submit(&pane(), "hi").await.expect_err("no server");
    assert!(matches!(error, EngineError::NoServer(_)), "{error}");

    // A socket file that a server left behind.
    let dir = tempfile::tempdir().expect("dir");
    let left = dir.path().join("s.sock");
    drop(std::os::unix::net::UnixListener::bind(&left).expect("bind"));
    let stale = HerdrEngine::new(HerdrConfig::socket(left));
    let error = stale.submit(&pane(), "hi").await.expect_err("refused");
    assert!(matches!(error, EngineError::NoServer(_)), "{error}");

    // Something else at the path: a server may be there.
    let file = dir.path().join("file");
    std::fs::write(&file, "").expect("file");
    let odd = HerdrEngine::new(HerdrConfig::socket(file.join("s.sock")));
    let error = odd
        .submit(&pane(), "hi")
        .await
        .expect_err("not a directory");
    assert!(matches!(error, EngineError::Unavailable(_)), "{error}");
}

#[tokio::test]
async fn t13_keys_and_text_keep_their_order() {
    let server = Server::start();
    for method in ["pane.send_keys", "pane.send_text"] {
        server.on(method, line(fixture("ok")));
    }
    let keys = [
        Input::Key(Key::F(5)),
        Input::Key(Key::Ctrl('a')),
        Input::Text("ไทย ".to_owned()),
        Input::Key(Key::Delete),
        Input::Key(Key::Home),
        Input::Key(Key::End),
        Input::Key(Key::PageUp),
        Input::Key(Key::PageDown),
        Input::Key(Key::Insert),
        Input::Key(Key::Alt('b')),
        Input::Key(Key::Alt(' ')),
        Input::Key(Key::AltEnter),
        Input::Key(Key::AltBackspace),
        Input::Key(Key::AltUp),
        Input::Key(Key::AltDown),
        Input::Key(Key::AltLeft),
        Input::Key(Key::AltRight),
        Input::Text("Enter".to_owned()),
    ];
    server
        .engine()
        .send_keys(&pane(), &keys)
        .await
        .expect("keys");
    let press = |keys: &[&str]| {
        let params = json!({ "pane_id": "w1:p1", "keys": keys });
        ("pane.send_keys".to_owned(), params)
    };
    let text = |text: &str| {
        let params = json!({ "pane_id": "w1:p1", "text": text });
        ("pane.send_text".to_owned(), params)
    };
    assert_eq!(
        server.params(),
        [
            press(&["F5", "ctrl+a"]),
            text("ไทย \x1b[3~\x1b[H\x1b[F\x1b[5~\x1b[6~\x1b[2~"),
            press(&[
                "alt+b",
                "alt+Space",
                "alt+Enter",
                "alt+Backspace",
                "alt+Up",
                "alt+Down",
                "alt+Left",
                "alt+Right",
            ]),
            text("Enter"),
        ]
    );
}

/// A `herdr` that notes what it was run with, then does `then`.
fn program(dir: &std::path::Path, then: &str) -> PathBuf {
    let path = dir.join("herdr");
    let noted = dir.display();
    let script = format!(
        "#!/bin/sh\necho \"$@\" >{noted}/args\necho \"$HERDR_SOCKET_PATH\" >{noted}/socket\n{then}\n"
    );
    std::fs::write(&path, script).expect("program");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&path, mode).expect("mode");
    path
}

const DETACHED: &str = r#"cat >"$(dirname "$0")/stdin"
echo '{"type":"terminal.frame","seq":1}'
echo '{"type":"terminal.closed","reason":"detached"}'"#;

fn resizing(server: &Server, then: &str) -> (HerdrEngine, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("dir");
    let config = HerdrConfig::socket(server.socket.clone())
        .with_program(program(dir.path(), then))
        .with_env(vec![("PATH".into(), "/usr/bin:/bin".into())])
        .with_timeout(Duration::from_millis(500));
    (HerdrEngine::new(config), dir)
}

/// `pane.get` of a pane with this terminal and this many rows.
fn pane_get(terminal: &str, rows: u16) -> Reply {
    let mut reply = fixture("pane_get");
    reply["result"]["pane"]["terminal_id"] = json!(terminal);
    reply["result"]["pane"]["scroll"]["viewport_rows"] = json!(rows);
    line(reply)
}

const SIZE: PaneSize = PaneSize {
    cols: 100,
    rows: 30,
};

async fn size_of(engine: &HerdrEngine) -> Option<PaneSize> {
    let request = ScreenRequest {
        size: true,
        ..ScreenRequest::text(10)
    };
    engine.peek(&pane(), &request).await.expect("peek").size
}

#[tokio::test]
async fn t13_resize_runs_the_control_command_and_lets_go() {
    let server = Server::start();
    server.on("pane.get", pane_get("term_1", 30));
    server.on("pane.read", line(fixture("pane_read")));
    let layout = json!({ "id": "1", "result": { "layout": { "panes": [
        { "pane_id": "w1:p1", "rect": { "width": 120, "height": 40 } }
    ] } } });
    server.on("pane.layout", line(layout));
    let (engine, dir) = resizing(&server, DETACHED);
    let own = Some(PaneSize {
        cols: 120,
        rows: 40,
    });
    assert_eq!(size_of(&engine).await, own);

    engine.resize(&pane(), SIZE).await.expect("resize");
    let noted = |name: &str| std::fs::read_to_string(dir.path().join(name)).expect("noted");
    assert_eq!(
        noted("args"),
        "terminal session control term_1 --cols 100 --rows 30\n"
    );
    assert_eq!(noted("socket"), format!("{}\n", server.socket.display()));
    assert_eq!(noted("stdin"), "{\"type\":\"terminal.release\"}\n");
    assert_eq!(size_of(&engine).await, Some(SIZE));

    // An attached window took the size back.
    server.on("pane.get", pane_get("term_1", 44));
    assert_eq!(size_of(&engine).await, own);
    server.on("pane.get", pane_get("term_1", 30));
    assert_eq!(size_of(&engine).await, Some(SIZE));

    // The pane id is used again, for another terminal.
    server.on("pane.get", pane_get("term_2", 30));
    assert_eq!(size_of(&engine).await, own);
    server.on("pane.get", pane_get("term_1", 30));
    assert_eq!(size_of(&engine).await, own, "forgotten");
}

#[tokio::test]
async fn t13_a_resize_that_did_not_happen_says_why() {
    let server = Server::start();
    server.on("pane.get", pane_get("term_1", 30));
    server.on("pane.read", line(fixture("pane_read")));
    let layout = json!({ "id": "1", "result": { "layout": { "panes": [] } } });
    server.on("pane.layout", line(layout));
    // It exits with 0 also when it refuses.
    let refused = r#"echo '{"type":"terminal.closed","reason":"already has an attached client"}'"#;
    let (engine, _dir) = resizing(&server, refused);
    let error = engine.resize(&pane(), SIZE).await.expect_err("refused");
    assert!(
        matches!(&error, EngineError::Rejected { message, .. } if message.contains("attached client")),
        "{error}"
    );
    assert_eq!(size_of(&engine).await, None, "not remembered");

    let (engine, _dir) = resizing(&server, "echo 'no server here' >&2; exit 1");
    let error = engine.resize(&pane(), SIZE).await.expect_err("failed");
    assert!(error.to_string().contains("no server here"), "{error}");

    let (engine, _dir) = resizing(&server, "exec sleep 5");
    let began = std::time::Instant::now();
    let error = engine.resize(&pane(), SIZE).await.expect_err("silent");
    assert_eq!(error, EngineError::Timeout);
    assert!(began.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn t13_each_action_is_one_request() {
    let server = Server::start();
    for method in ["pane.send_input", "pane.send_keys", "pane.close"] {
        server.on(method, line(fixture("ok")));
    }
    server.on("pane.read", line(fixture("pane_read")));
    let engine = server.engine();
    engine.submit(&pane(), "a\nb ไทย").await.expect("submit");
    let keys = [
        Key::Down,
        Key::BackTab,
        Key::Ctrl('c'),
        Key::Ctrl('d'),
        Key::Char(' '),
        Key::Char('y'),
    ]
    .map(Input::Key);
    engine.send_keys(&pane(), &keys).await.expect("keys");
    let screen = engine
        .peek(&pane(), &ScreenRequest::text(80))
        .await
        .expect("peek");
    assert!(screen.text.contains("stand-in ready"));
    engine.stop_session(&pane()).await.expect("close");
    assert_eq!(
        server.params(),
        [
            (
                "pane.send_input".to_owned(),
                json!({ "pane_id": "w1:p1", "text": "a\nb ไทย", "keys": ["Enter"] })
            ),
            (
                "pane.send_keys".to_owned(),
                json!({ "pane_id": "w1:p1", "keys": ["Down", "shift+tab", "ctrl+c", "ctrl+d", "Space", "y"] })
            ),
            (
                "pane.read".to_owned(),
                json!({ "pane_id": "w1:p1", "source": "recent_unwrapped", "lines": 80, "format": "text" })
            ),
            ("pane.close".to_owned(), json!({ "pane_id": "w1:p1" })),
        ]
    );
}

fn pane_running(labelled: bool, process: &str, cwd: &str) -> Server {
    let server = Server::start();
    let mut list = fixture("pane_list");
    if !labelled {
        list["result"]["panes"] = json!([]);
    }
    server.on("pane.list", line(list));
    server.on("pane.get", line(fixture("pane_get")));
    let mut processes = fixture("process_info");
    processes["result"]["process_info"]["foreground_processes"] =
        json!([{ "pid": 1, "name": process, "cwd": cwd }]);
    server.on("pane.process_info", line(processes));
    server.on("workspace.create", line(fixture("workspace_create")));
    for method in ["pane.rename", "pane.close", "pane.send_input"] {
        server.on(method, line(fixture("ok")));
    }
    server
}

fn spec() -> SessionSpec {
    SessionSpec {
        label: label(),
        cwd: "/srv/work".into(),
        env: vec![("A".into(), "x y".into())],
        env_from_file: Vec::new(),
        argv: vec!["claude".into(), "it's".into()],
    }
}

fn changes(server: &Server) -> Vec<(String, Value)> {
    let mut calls = server.params();
    calls.retain(|(m, _)| !matches!(m.as_str(), "pane.list" | "pane.get" | "pane.process_info"));
    calls
}

fn typed(pane: &str) -> (String, Value) {
    let text = r"A='x y' 'claude' 'it'\''s'";
    (
        "pane.send_input".into(),
        json!({ "pane_id": pane, "text": text, "keys": ["Enter"] }),
    )
}

#[tokio::test]
async fn t22_a_new_pane_is_labelled_then_typed_into() {
    let server = pane_running(false, "bash", "/srv/work");
    let found = server.engine().start_session(&spec()).await.expect("start");
    assert_eq!(found.session, SessionRef("w2:p1".into()));
    assert_eq!(
        changes(&server),
        [
            (
                "workspace.create".to_owned(),
                json!({ "cwd": "/srv/work", "focus": false })
            ),
            (
                "pane.rename".to_owned(),
                json!({ "pane_id": "w2:p1", "label": "zuis-a-0a1b2c3d" })
            ),
            typed("w2:p1"),
        ]
    );
}

#[tokio::test]
async fn t22_a_shell_pane_at_home_is_used_again() {
    let server = pane_running(true, "bash", "/srv/work");
    server.engine().start_session(&spec()).await.expect("start");
    assert_eq!(changes(&server), [typed("w1:p1")]);
}

#[tokio::test]
async fn t22_nothing_is_typed_unless_a_shell_waits_at_home() {
    for (process, cwd, code) in [
        ("claude", "/srv/work", "pane_busy"),
        ("vim", "/srv/work", "pane_busy"),
        ("bash", "/srv/other", "wrong_directory"),
    ] {
        let server = pane_running(true, process, cwd);
        let error = server.engine().start_session(&spec()).await;
        let Err(EngineError::Rejected { code: got, .. }) = error else {
            panic!("{process}: {error:?}");
        };
        assert_eq!(got, code);
        assert!(changes(&server).is_empty(), "{process}");
    }
}

#[tokio::test]
async fn t22_a_new_pane_without_a_shell_is_closed() {
    let server = pane_running(false, "vim", "/srv/work");
    let error = server.engine().start_session(&spec()).await;
    assert!(matches!(error, Err(EngineError::Rejected { .. })));
    let methods: Vec<_> = changes(&server).into_iter().map(|(m, _)| m).collect();
    assert_eq!(methods, ["workspace.create", "pane.rename", "pane.close"]);
}

/// A stand-in for the `herdr` program that notes how it was run.
fn noting_program(dir: &std::path::Path) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let program = dir.join("noting-herdr");
    let notes = dir.join("notes");
    let script = format!(
        "#!/bin/sh\nif [ -r /proc/$$/stat ]; then read -r _ _ _ _ _ sid _ < /proc/$$/stat; else sid=$(ps -o pgid= -p $$ | tr -d ' '); fi\necho \"$* mark=$MARK leader=$((sid == $$))\" >> {}\n",
        notes.display()
    );
    std::fs::write(&program, script).expect("script");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("mode");
    (program, notes)
}

#[tokio::test]
async fn t16_a_missing_server_is_started_detached() {
    let dir = tempfile::tempdir_in("/tmp").expect("dir");
    let (program, notes) = noting_program(dir.path());
    let config = HerdrConfig::session("zuis-try-unit", dir.path(), dir.path().join("log/h.log"))
        .with_program(program)
        .with_env(vec![("MARK".into(), "1".into())]);
    assert_eq!(
        config.socket_path(),
        dir.path().join("herdr/sessions/zuis-try-unit/herdr.sock")
    );

    let off = HerdrEngine::new(config.clone().without_spawn());
    assert!(off.ensure_running().await.is_err());
    assert!(!notes.exists(), "not allowed to start");

    let error = HerdrEngine::new(config).ensure_running().await;
    assert!(matches!(error, Err(EngineError::NoServer(_))), "{error:?}");
    let noted = std::fs::read_to_string(&notes).expect("notes");
    assert_eq!(noted, "--session zuis-try-unit server mark=1 leader=1\n");
}

#[tokio::test]
async fn t16_a_running_server_is_left_alone() {
    let server = Server::start();
    server.on("ping", line(fixture("ping")));
    server.engine().ensure_running().await.expect("running");
    assert_eq!(server.params().len(), 1);
}

#[test]
fn t16_the_default_session_has_its_own_socket_path() {
    let at = |name| {
        let config = HerdrConfig::session(name, "/srv/c".as_ref(), "/srv/log".into());
        config.socket_path().to_owned()
    };
    assert_eq!(at("default"), PathBuf::from("/srv/c/herdr/herdr.sock"));
    assert_eq!(at("x"), PathBuf::from("/srv/c/herdr/sessions/x/herdr.sock"));
}

#[tokio::test]
async fn t23_a_screen_to_draw_again_keeps_colours_and_row_breaks() {
    let server = Server::start();
    server.on("pane.read", line(fixture("pane_read")));
    let layout = json!({ "id": "1", "result": { "type": "pane_layout", "layout": { "panes": [
        { "pane_id": "w1:p2", "rect": { "width": 10, "height": 5 } },
        { "pane_id": "w1:p1", "rect": { "width": 120, "height": 40 } },
    ] } } });
    server.on("pane.layout", line(layout));
    let engine = server.engine();

    let mut ask = ScreenRequest::text(200);
    ask.ansi = true;
    let history = engine.peek(&pane(), &ask).await.expect("history");
    assert_eq!(history.size, None);

    ask.visible = true;
    ask.size = true;
    let live = engine.peek(&pane(), &ask).await.expect("live");
    assert_eq!(
        live.size,
        Some(PaneSize {
            cols: 120,
            rows: 40
        })
    );

    assert_eq!(
        server.params(),
        [
            (
                "pane.read".to_owned(),
                json!({ "pane_id": "w1:p1", "source": "recent", "format": "ansi", "lines": 200 })
            ),
            (
                "pane.read".to_owned(),
                json!({ "pane_id": "w1:p1", "source": "visible", "format": "ansi" })
            ),
            ("pane.layout".to_owned(), json!({ "pane_id": "w1:p1" })),
        ]
    );
}

#[tokio::test]
async fn t17_a_server_does_not_get_the_name_of_a_bot() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir_in("/tmp").expect("dir");
    let program = dir.path().join("dumping-herdr");
    let dump = dir.path().join("env");
    let script = format!("#!/bin/sh\nenv > {}\n", dump.display());
    std::fs::write(&program, script).expect("script");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let given = [
        ("ZUIS_BOT", "ann"),
        // Only that name: another that starts with it stays.
        ("ZUIS_BOTTLE", "kept"),
        ("MARK", "kept"),
    ];
    let config = HerdrConfig::session("zuis-try-env", dir.path(), dir.path().join("log/h.log"))
        .with_program(program)
        .with_env(given.map(|(k, v)| (k.into(), v.into())).to_vec());
    let _ = HerdrEngine::new(config).ensure_running().await;
    let mut dumped = String::new();
    for _ in 0..100 {
        dumped = std::fs::read_to_string(&dump).unwrap_or_default();
        if dumped.contains("MARK=") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let names: Vec<_> = dumped.lines().filter_map(|l| l.split('=').next()).collect();
    assert!(names.contains(&"MARK"), "the server ran: {dumped:?}");
    assert!(names.contains(&"ZUIS_BOTTLE"), "{names:?}");
    assert!(!names.contains(&"ZUIS_BOT"), "{names:?}");
}
