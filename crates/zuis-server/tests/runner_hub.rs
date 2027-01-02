//! The node's side of the runner protocol, with a hand-written runner at the
//! other end of the socket (@ref RUNNER-1).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;
use zuis_claude::ClaudeCode;
use zuis_core::terminal::{
    BotLabel, ConfigDir, EngineError, EngineKind, KindTable, TerminalBinding, builtin_profiles,
};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, FilesError, KindName, Lifecycle, ProfileName,
    RunnerTokens, Timestamp,
};
use zuis_docker::RunnerLink;
use zuis_runner_proto::calls::*;
use zuis_runner_proto::{Code, ErrorBody, Frame, Kind, PROTOCOL_VERSION, encode_data, paths};
use zuis_server::registry::{ProfileBase, SqliteRegistry};
use zuis_server::runner::{CallError, ListenError, RunnerHub, RunnerListener, RunnerSends, Timing};
use zuis_server::tokens::RunnerTokenStore;

const ENGINES: &[EngineKind] = &[EngineKind("herdr")];
type Ws = WebSocketStream<UnixStream>;

fn name(s: &str) -> BotName {
    BotName::new(s).expect("name")
}

fn binding(bot: &str) -> Binding {
    Binding {
        bot: name(bot),
        profile: ProfileName::new("claude").expect("profile"),
        home: "/srv/bots/x".into(),
        kind: KindName("claude-code".into()),
        agent: AgentBinding::Terminal(TerminalBinding {
            engine: ENGINES[0],
            label: BotLabel(format!("zuis-{bot}-0a1b2c3d")),
            expect_process: "claude".into(),
            config_dir: Some(ConfigDir {
                path: "/srv/claude".into(),
                explicit: true,
            }),
            agent_session: None,
        }),
        runtime: zuis_core::RuntimeName::new("docker"),
        boxed: Some("box".into()),
        lifecycle: Lifecycle::Started,
        while_working: Default::default(),
        can_steer: None,
        agent_seen: false,
        started_at: None,
        epoch: 1,
        created_at: Timestamp::from_unix_timestamp(1_800_000_000).expect("time"),
        last_active_at: None,
    }
}

/// What `bot.send` reaches: it records who sent.
#[derive(Default)]
struct Sends(Mutex<Vec<(String, String, String)>>);

#[async_trait]
impl RunnerSends for Sends {
    async fn send(&self, from: &BotName, request: SendReq) -> SendRes {
        // A Send now that is a long time at its bot.
        if request.text == "slow" {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        self.0
            .lock()
            .unwrap()
            .push((from.to_string(), request.to, request.text));
        SendRes {
            status: 200,
            body: serde_json::json!({"outcome": "sent"}),
        }
    }

    async fn interrupt(&self, from: &BotName, request: InterruptReq) -> SendRes {
        self.0
            .lock()
            .unwrap()
            .push((from.to_string(), request.to, "interrupt".into()));
        SendRes {
            status: 204,
            body: serde_json::Value::Null,
        }
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    state: PathBuf,
    socket: PathBuf,
    registry: Arc<SqliteRegistry>,
    tokens: Arc<RunnerTokenStore>,
    hub: Arc<RunnerHub>,
    sends: Arc<Sends>,
}

async fn rig_with(timing: Timing) -> Rig {
    let dir = tempfile::tempdir().expect("dir");
    let state = dir.path().join("state");
    std::fs::create_dir(&state).unwrap();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
    let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new())]);
    let base = ProfileBase {
        fixed: builtin_profiles(&kinds).expect("profiles"),
        kinds,
        user_home: "/srv/user".into(),
    };
    let registry = SqliteRegistry::open(&state, ENGINES, base)
        .await
        .expect("open");
    for bot in ["alice", "bob"] {
        registry.save(&binding(bot)).expect("save");
    }
    let tokens = Arc::new(registry.runner_tokens());
    let hub = RunnerHub::new(timing);
    let sends = Arc::new(Sends::default());
    hub.set_sender(sends.clone());
    let listener = RunnerListener::bind(&state).expect("bind");
    let socket = listener.path().to_owned();
    tokio::spawn(listener.serve(hub.clone(), tokens.clone()));
    Rig {
        _dir: dir,
        state,
        socket,
        registry: Arc::new(registry),
        tokens,
        hub,
        sends,
    }
}

async fn rig() -> Rig {
    rig_with(Timing::default()).await
}

impl Rig {
    async fn token(&self, bot: &str) -> String {
        self.tokens
            .issue(&name(bot))
            .await
            .unwrap()
            .expose()
            .to_owned()
    }

    async fn connect(&self, token: &str) -> Ws {
        let stream = UnixStream::connect(&self.socket).await.unwrap();
        let mut request = format!("ws://localhost{}", paths::RUNNER_ROUTE)
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
        tokio_tungstenite::client_async(request, stream)
            .await
            .expect("upgrade")
            .0
    }

    /// Connects and says hello; returns the socket and the answer.
    async fn join(&self, bot: &str, protocol: u32, resume_from: u64) -> (Ws, Frame) {
        let token = self.token(bot).await;
        self.join_with(&token, bot, bot, protocol, resume_from)
            .await
    }

    async fn join_with(
        &self,
        token: &str,
        frame_bot: &str,
        hello_bot: &str,
        protocol: u32,
        resume_from: u64,
    ) -> (Ws, Frame) {
        self.join_as(
            token,
            frame_bot,
            hello_bot,
            protocol,
            env!("CARGO_PKG_VERSION"),
            resume_from,
        )
        .await
    }

    async fn join_as(
        &self,
        token: &str,
        frame_bot: &str,
        hello_bot: &str,
        protocol: u32,
        runner_version: &str,
        resume_from: u64,
    ) -> (Ws, Frame) {
        let mut ws = self.connect(token).await;
        let hello = Frame::request::<BotHello>(
            frame_bot,
            1,
            &HelloReq {
                protocol,
                runner_version: runner_version.into(),
                bot: hello_bot.into(),
                uid: 1000,
                resume_from,
            },
        );
        ws.send(Message::Text(hello.to_text().into()))
            .await
            .unwrap();
        let answer = next_frame(&mut ws).await.expect("an answer to the hello");
        (ws, answer)
    }
}

async fn next_frame(ws: &mut Ws) -> Option<Frame> {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => return Frame::from_text(&text).ok(),
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) | Err(_) => return None,
            Ok(Some(Ok(_))) => {}
        }
    }
}

/// The next answer; what the node asks of the runner on its own (the question
/// after a gap) is passed over.
async fn next_answer(ws: &mut Ws) -> Option<Frame> {
    while let Some(frame) = next_frame(ws).await {
        if frame.is_answer() {
            return Some(frame);
        }
    }
    None
}

/// Whether the socket ends, whatever the node still sends before.
async fn ends(ws: &mut Ws) -> bool {
    next_answer(ws).await.is_none()
}

/// Answers each request of the node by `reply` until the socket ends.
fn serve_fake(mut ws: Ws, reply: impl Fn(&Frame) -> Option<Frame> + Send + 'static) {
    tokio::spawn(async move {
        while let Some(frame) = next_frame(&mut ws).await {
            if let Some(answer) = reply(&frame) {
                let _ = ws.send(Message::Text(answer.to_text().into())).await;
            }
        }
    });
}

fn herdr_runner(frame: &Frame) -> Option<Frame> {
    Some(match frame.kind {
        Kind::TermCheck => frame.ok::<TermCheck>(&CheckRes {
            version: "0.5.1".into(),
        }),
        Kind::FilesRead => frame.ok::<FilesRead>(&ReadRes {
            data: encode_data(b"hello"),
        }),
        Kind::FilesStat => frame.fail(&ErrorBody::new(Code::FilesNotFound, "no")),
        Kind::TermFind => frame.ok::<TermFind>(&FindRes { found: vec![] }),
        _ => return None,
    })
}

/// A request without a valid token gets nothing, not even an error: the
/// connection is closed.
async fn gets_nothing(socket: &Path, request: &str) {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut got)).await;
    assert!(read.is_ok(), "the connection was left open: {request:?}");
    assert!(
        got.is_empty(),
        "something was answered: {:?}",
        String::from_utf8_lossy(&got)
    );
}

fn upgrade(path: &str, auth: Option<&str>) -> String {
    let auth = auth.map_or(String::new(), |a| format!("Authorization: {a}\r\n"));
    format!(
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n{auth}\r\n"
    )
}

// @proves node-socket.token-required
#[tokio::test]
async fn a_request_without_a_valid_token_gets_nothing_but_the_close() {
    let r = rig().await;
    let good = r.token("alice").await;
    gets_nothing(&r.socket, &upgrade(paths::RUNNER_ROUTE, None)).await;
    gets_nothing(
        &r.socket,
        &upgrade(paths::RUNNER_ROUTE, Some("Bearer nope")),
    )
    .await;
    gets_nothing(
        &r.socket,
        &upgrade(paths::RUNNER_ROUTE, Some(&format!("Basic {good}"))),
    )
    .await;
    gets_nothing(&r.socket, &upgrade(paths::RUNNER_ROUTE, Some(&good))).await;
    // The route is the one thing served.
    gets_nothing(
        &r.socket,
        &upgrade("/v1/bots", Some(&format!("Bearer {good}"))),
    )
    .await;
    gets_nothing(
        &r.socket,
        &format!("GET /v1/health HTTP/1.1\r\nAuthorization: Bearer {good}\r\n\r\n"),
    )
    .await;
    // Not even a request.
    gets_nothing(&r.socket, "hello\r\n\r\n").await;
    // And the token itself works.
    let (_ws, answer) = r
        .join_with(&good, "alice", "alice", PROTOCOL_VERSION, 1)
        .await;
    assert!(answer.answer::<BotHello>().unwrap().is_ok());
}

/// A credential of the API is not a token of a runner.
// @proves node-socket.credentials-apart
#[tokio::test]
async fn a_credential_of_the_api_is_refused_on_this_socket() {
    let r = rig().await;
    let jwt = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJ4In0.c2ln";
    gets_nothing(
        &r.socket,
        &upgrade(paths::RUNNER_ROUTE, Some(&format!("Bearer {jwt}"))),
    )
    .await;
    gets_nothing(
        &r.socket,
        &upgrade(paths::RUNNER_ROUTE, Some("Bearer zuis_secret_of_a_client")),
    )
    .await;
}

/// A new token is made at each start; the one of the start before is refused.
// @proves node-socket.token-voided
#[tokio::test]
async fn the_old_token_is_refused_after_a_new_start() {
    let r = rig().await;
    let old = r.token("alice").await;
    let new = r.token("alice").await;
    gets_nothing(
        &r.socket,
        &upgrade(paths::RUNNER_ROUTE, Some(&format!("Bearer {old}"))),
    )
    .await;
    let (_ws, answer) = r
        .join_with(&new, "alice", "alice", PROTOCOL_VERSION, 1)
        .await;
    assert!(answer.answer::<BotHello>().unwrap().is_ok());
}

/// The token of bot a says nothing for bot b.
// @proves node-socket.one-bot-per-token
#[tokio::test]
async fn a_hello_for_bot_b_with_the_token_of_bot_a_is_refused() {
    let r = rig().await;
    let a = r.token("alice").await;
    for (frame_bot, hello_bot) in [("bob", "bob"), ("alice", "bob"), ("bob", "alice")] {
        let (mut ws, answer) = r
            .join_with(&a, frame_bot, hello_bot, PROTOCOL_VERSION, 1)
            .await;
        let error = answer.answer::<BotHello>().unwrap().unwrap_err();
        assert_eq!(error.code, Code::UnknownBot, "{frame_bot}/{hello_bot}");
        assert!(next_frame(&mut ws).await.is_none(), "the connection ends");
        assert!(!r.hub.connected(&name("bob")));
        assert!(!r.hub.connected(&name("alice")));
    }
}

#[tokio::test]
async fn a_runner_that_said_hello_answers_the_calls_of_the_node() {
    let r = rig().await;
    let (ws, answer) = r.join("alice", PROTOCOL_VERSION, 1).await;
    assert!(answer.answer::<BotHello>().unwrap().is_ok());
    serve_fake(ws, herdr_runner);
    let engine = r.hub.engine(&name("alice"));
    assert_eq!(engine.check().await.unwrap().version, "0.5.1");
    assert_eq!(engine.kind(), EngineKind("herdr"));
    let files = r.hub.files(&name("alice"));
    assert_eq!(files.read(Path::new("/x"), 0, 10).await.unwrap(), b"hello");
    assert_eq!(
        files.stat(Path::new("/x")).await.unwrap_err(),
        FilesError::NotFound
    );
    // A read over the limit is not asked.
    assert!(matches!(
        files.read(Path::new("/x"), 0, u64::MAX).await,
        Err(FilesError::TooLarge { .. })
    ));
}

#[tokio::test]
async fn with_no_runner_every_call_is_unavailable_and_nothing_is_sent() {
    let r = rig().await;
    let engine = r.hub.engine(&name("alice"));
    assert!(matches!(
        engine.check().await,
        Err(EngineError::Unavailable(_))
    ));
    assert!(matches!(
        engine.find(&BotLabel("zuis-alice-0a1b2c3d".into())).await,
        Err(EngineError::Unavailable(_))
    ));
    assert!(matches!(
        r.hub.files(&name("alice")).list(Path::new("/")).await,
        Err(FilesError::Unavailable(_))
    ));
    // A runner that went away leaves the same.
    let (ws, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    assert!(r.hub.connected(&name("alice")));
    drop(ws);
    for _ in 0..100 {
        if !r.hub.connected(&name("alice")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(matches!(
        engine.check().await,
        Err(EngineError::Unavailable(_))
    ));
}

#[tokio::test]
async fn a_call_waits_on_the_wall_clock_and_times_out() {
    let r = rig_with(Timing {
        request: Duration::from_millis(200),
        provision: Duration::from_secs(30),
    })
    .await;
    let (ws, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    serve_fake(ws, |_| None);
    let started = std::time::Instant::now();
    assert!(matches!(
        r.hub.engine(&name("alice")).check().await,
        Err(EngineError::Timeout)
    ));
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn a_connection_that_breaks_during_a_call_is_lost_not_unavailable() {
    let r = rig().await;
    let (mut ws, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    tokio::spawn(async move {
        let _ = next_frame(&mut ws).await;
        drop(ws);
    });
    let got = r
        .hub
        .call::<TermCheck>(&name("alice"), &Empty {}, Duration::from_secs(5))
        .await;
    assert_eq!(got.unwrap_err(), CallError::Lost);
}

#[tokio::test]
async fn a_newer_connection_replaces_the_older_which_is_closed() {
    let r = rig().await;
    let (mut first, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    let (second, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    serve_fake(second, herdr_runner);
    assert!(ends(&mut first).await, "the old one is closed");
    assert_eq!(
        r.hub.engine(&name("alice")).check().await.unwrap().version,
        "0.5.1"
    );
    assert!(r.hub.connected(&name("alice")));
}

#[tokio::test]
async fn another_protocol_is_closed_with_the_version_wanted_and_the_bot_is_unavailable() {
    let r = rig().await;
    let (mut ws, answer) = r.join("alice", PROTOCOL_VERSION + 1, 1).await;
    let error = answer.answer::<BotHello>().unwrap().unwrap_err();
    assert_eq!(error.code, Code::UnsupportedVersion);
    assert_eq!(error.wanted.unwrap().protocol, PROTOCOL_VERSION);
    assert!(next_frame(&mut ws).await.is_none());
    assert!(!r.hub.connected(&name("alice")));
    let why = r.hub.unavailable(&name("alice")).expect("a reason");
    assert!(why.contains("protocol"), "{why}");
    match r.hub.engine(&name("alice")).check().await {
        Err(EngineError::Unavailable(detail)) => assert_eq!(detail, why),
        other => panic!("{other:?}"),
    }
    // A runner of the right version clears it.
    let (_ws, answer) = r.join("alice", PROTOCOL_VERSION, 1).await;
    assert!(answer.answer::<BotHello>().unwrap().is_ok());
    assert_eq!(r.hub.unavailable(&name("alice")), None);
}

#[tokio::test]
async fn the_first_hello_is_a_gap_and_a_gap_is_counted_once_for_each_connection() {
    let r = rig().await;
    let alice = name("alice");
    let (ws, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    assert_eq!(r.hub.gaps(&alice), 1, "the first hello after a restart");
    drop(ws);
    // The runner numbered nothing since: not a gap.
    let (ws, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    assert_eq!(r.hub.gaps(&alice), 1);
    drop(ws);
    // It numbered five more: a gap, once.
    let (_ws, _) = r.join("alice", PROTOCOL_VERSION, 7).await;
    assert_eq!(r.hub.gaps(&alice), 2);
}

#[tokio::test]
async fn the_hello_is_waited_for_from_the_arm() {
    let r = rig().await;
    let alice = name("alice");
    r.hub.arm(&alice);
    assert!(!r.hub.wait_hello(&alice, Duration::from_millis(100)).await);
    let (_ws, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    assert!(r.hub.wait_hello(&alice, Duration::from_secs(1)).await);
    // A hello before the arm does not count after it.
    r.hub.arm(&alice);
    assert!(!r.hub.wait_hello(&alice, Duration::from_millis(100)).await);
}

// @proves node-socket.one-bot-per-token
#[tokio::test]
async fn a_send_of_a_bot_reaches_the_node_as_that_bot_and_not_as_another() {
    let r = rig().await;
    let (mut ws, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    let send = Frame::request::<BotSend>(
        "alice",
        7,
        &SendReq {
            to: "bob".into(),
            text: "hi".into(),
            mode: None,
        },
    );
    ws.send(Message::Text(send.to_text().into())).await.unwrap();
    let answer = next_answer(&mut ws).await.unwrap();
    assert_eq!(answer.answer::<BotSend>().unwrap().unwrap().status, 200);
    assert_eq!(
        *r.sends.0.lock().unwrap(),
        [("alice".to_owned(), "bob".to_owned(), "hi".to_owned())]
    );
    // A frame that names another bot is not run.
    let other = Frame::request::<BotSend>(
        "bob",
        8,
        &SendReq {
            to: "alice".into(),
            text: "as bob".into(),
            mode: None,
        },
    );
    ws.send(Message::Text(other.to_text().into()))
        .await
        .unwrap();
    let answer = next_answer(&mut ws).await.unwrap();
    assert_eq!(
        answer.answer::<BotSend>().unwrap().unwrap_err().code,
        Code::UnknownBot
    );
    assert_eq!(r.sends.0.lock().unwrap().len(), 1);
}

// A Send now can take many seconds: what else the runner asks is answered
// meanwhile.
#[tokio::test]
async fn a_slow_send_does_not_hold_up_an_interrupt_of_the_same_runner() {
    let r = rig().await;
    let (mut ws, _) = r.join("alice", PROTOCOL_VERSION, 1).await;
    let slow = Frame::request::<BotSend>(
        "alice",
        7,
        &SendReq {
            to: "bob".into(),
            text: "slow".into(),
            mode: Some("now".into()),
        },
    );
    ws.send(Message::Text(slow.to_text().into())).await.unwrap();
    let interrupt =
        Frame::request::<BotInterrupt>("alice", 8, &InterruptReq { to: "carol".into() });
    ws.send(Message::Text(interrupt.to_text().into()))
        .await
        .unwrap();
    let first = next_answer(&mut ws).await.unwrap();
    assert_eq!(first.id, Some(8));
    assert_eq!(first.answer::<BotInterrupt>().unwrap().unwrap().status, 204);
    let second = next_answer(&mut ws).await.unwrap();
    assert_eq!(second.id, Some(7));
    assert_eq!(second.answer::<BotSend>().unwrap().unwrap().status, 200);
}

// @proves node-socket.private-state
#[tokio::test]
async fn the_socket_is_for_runners_and_needs_a_private_state_folder() {
    let r = rig().await;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(r.socket.parent().unwrap()), 0o755);
    assert_eq!(mode(&r.socket), 0o666);
    assert_eq!(r.socket, paths::node_socket(&r.state));
    // A state folder others can read: no socket.
    let open = tempfile::tempdir().unwrap();
    std::fs::set_permissions(open.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    match RunnerListener::bind(open.path()) {
        Err(ListenError::StateNotPrivate(p)) => assert_eq!(p, open.path()),
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("a listener on a state folder of mode 0755"),
    }
    assert!(!paths::node_folder(open.path()).exists());
    let _ = &r.registry;
}

/// What the node says of a failure, and what it prints, has no token.
#[tokio::test]
async fn a_token_is_not_in_what_the_node_says_of_a_failure() {
    let r = rig().await;
    let token = r.token("alice").await;
    let (_ws, answer) = r
        .join_with(&token, "alice", "bob", PROTOCOL_VERSION, 1)
        .await;
    let error = answer.answer::<BotHello>().unwrap().unwrap_err();
    assert!(!format!("{error:?} {error}").contains(&token));
    let why = format!(
        "{:?}",
        r.hub
            .call::<TermCheck>(&name("bob"), &Empty {}, Duration::from_secs(1))
            .await
    );
    assert!(!why.contains(&token));
    let bound = RunnerListener::bind(&r.state).err().map(|e| e.to_string());
    assert!(!bound.unwrap_or_default().contains(&token));
}

/// A runner of another version than the node's is closed too, with the version wanted.
#[tokio::test]
async fn a_runner_of_another_version_is_closed_with_the_version_wanted() {
    let r = rig().await;
    let token = r.token("alice").await;
    let (mut ws, answer) = r
        .join_as(&token, "alice", "alice", PROTOCOL_VERSION, "0.0.1", 1)
        .await;
    let error = answer.answer::<BotHello>().unwrap().unwrap_err();
    assert_eq!(error.code, Code::UnsupportedVersion);
    assert_eq!(
        error.wanted.unwrap().runner_version,
        env!("CARGO_PKG_VERSION")
    );
    assert!(ends(&mut ws).await);
    assert!(r.hub.unavailable(&name("alice")).unwrap().contains("0.0.1"));
}

/// A runner of a bot whose Claude is always ready. `typed` is what it was told
/// to submit.
fn ready_runner(typed: Arc<Mutex<Vec<String>>>) -> impl Fn(&Frame) -> Option<Frame> + Send {
    move |frame: &Frame| {
        Some(match frame.kind {
            Kind::TermCheck => frame.ok::<TermCheck>(&CheckRes {
                version: "0.5.1".into(),
            }),
            Kind::TermFind => frame.ok::<TermFind>(&FindRes {
                found: vec![zuis_runner_proto::body::WireFound {
                    session: "p1".into(),
                    foreground: vec!["claude".into()],
                    agent: Some("claude".into()),
                    hint: zuis_runner_proto::body::WireHint::Idle,
                }],
            }),
            Kind::TermPeek => frame.ok::<TermPeek>(&zuis_runner_proto::body::WireScreen {
                text: "screen".into(),
                size: None,
            }),
            Kind::TermSubmit => {
                let request = frame.request_body::<SubmitReq>().ok()?;
                typed.lock().unwrap().push(request.text);
                frame.ok::<TermSubmit>(&Empty {})
            }
            _ => return None,
        })
    }
}

/// Messages wait while a bot's runner is away, and arrive once each when it is
/// back (@ref CORE-14).
#[tokio::test]
async fn what_waits_behind_a_runner_arrives_after_it_was_away() {
    let r = rig().await;
    let mut bot = binding("alice");
    bot.runtime = zuis_core::RuntimeName::new("local");
    bot.boxed = None;
    r.registry.save(&bot).expect("save");
    let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new())]);
    let registry = r.registry.clone();
    let runtimes = Arc::new(zuis_core::RuntimeSet::new(vec![Arc::new(
        zuis_server::local::LocalRuntime::new(
            vec![r.hub.engine(&name("alice"))],
            Arc::new(zuis_server::home::HomeDirs::in_dir(r.state.join("homes"))),
            r.state.join("sessions"),
        ),
    )]));
    let queue = Arc::new(zuis_server::queue::Queue::new(registry.db()));
    let agent = zuis_core::terminal::TerminalAgent::new(runtimes.clone(), kinds);
    let core = zuis_core::Core::new(
        registry.clone(),
        runtimes,
        registry.clone(),
        vec![Arc::new(agent)],
    );
    let core = Arc::new(core.with_queue(queue.clone()));
    core.start_queue().await.expect("queue");

    let typed = Arc::new(Mutex::new(Vec::new()));
    let token = r.token("alice").await;
    let (ws, _) = r
        .join_with(&token, "alice", "alice", PROTOCOL_VERSION, 1)
        .await;
    let (drop_it, dropped) = tokio::sync::oneshot::channel::<()>();
    let serving = serve_until(ws, ready_runner(typed.clone()), dropped);

    let send = async |text: &str| {
        let command = zuis_core::Command::SendMessage {
            bot: name("alice"),
            text: text.into(),
            from_bot: None,
            mode: None,
        };
        let context = zuis_core::Context {
            caller: zuis_core::Caller::Local,
        };
        match core.execute(&context, command).await.expect("send") {
            zuis_core::CommandOutput::Sent(sent) => sent.outcome.as_str().to_owned(),
            other => panic!("not a send: {other:?}"),
        }
    };
    // The first look begins the gap, so even this one waits.
    for text in ["one", "two", "three"] {
        assert_eq!(send(text).await, "queued");
    }
    drop_it.send(()).expect("serving");
    serving.await.expect("the runner");
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert!(typed.lock().unwrap().is_empty());

    let (ws, _) = r
        .join_with(&token, "alice", "alice", PROTOCOL_VERSION, 1)
        .await;
    serve_fake(ws, ready_runner(typed.clone()));
    for _ in 0..200 {
        if typed.lock().unwrap().len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(*typed.lock().unwrap(), ["one", "two", "three"]);
}

/// [`serve_fake`], until `stop` says to drop the socket.
fn serve_until(
    mut ws: Ws,
    reply: impl Fn(&Frame) -> Option<Frame> + Send + 'static,
    mut stop: tokio::sync::oneshot::Receiver<()>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut stop => return,
                frame = next_frame(&mut ws) => {
                    let Some(frame) = frame else { return };
                    if let Some(answer) = reply(&frame) {
                        let _ = ws.send(Message::Text(answer.to_text().into())).await;
                    }
                }
            }
        }
    })
}
