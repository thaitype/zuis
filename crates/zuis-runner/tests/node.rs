//! The real `zuis-runner` against the node's side of the protocol: the hub and
//! the listener of zuisd (@ref RUNNER-1). No Herdr runs here, so what is reached is
//! the files, the readers, the setup of the home, the send, and the refusal of a
//! token that is not the current one.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use zuis_claude::ClaudeCode;
use zuis_core::terminal::{
    AgentKind, BotLabel, ConfigDir, EngineError, EngineKind, KindTable, TerminalBinding, Where,
    builtin_profiles,
};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRegistry, FilesError, KindName, Lifecycle, ProfileName,
    RunnerTokens, Timestamp,
};
use zuis_docker::RunnerLink;
use zuis_runner_proto::calls::{InterruptReq, PrepareReq, ProvisionReq, SendReq, SendRes};
use zuis_server::registry::{ProfileBase, SqliteRegistry};
use zuis_server::runner::{RunnerHub, RunnerListener, RunnerSends, Timing};

const ENGINES: &[EngineKind] = &[EngineKind("herdr")];

fn name(s: &str) -> BotName {
    BotName::new(s).unwrap()
}

#[derive(Default)]
struct Sends(Mutex<Vec<(String, String, String)>>);

#[async_trait]
impl RunnerSends for Sends {
    async fn send(&self, from: &BotName, request: SendReq) -> SendRes {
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
    dir: tempfile::TempDir,
    _registry: SqliteRegistry,
    tokens: Arc<zuis_server::tokens::RunnerTokenStore>,
    hub: Arc<RunnerHub>,
    sends: Arc<Sends>,
    socket: PathBuf,
    state: PathBuf,
    serving: tokio::task::JoinHandle<()>,
}

impl Rig {
    fn home(&self) -> PathBuf {
        self.dir.path().join("zuis-home/node/bots/bot-a")
    }

    fn run_dir(&self) -> PathBuf {
        self.dir.path().join("run")
    }

    /// The real program, with the token of `token`.
    fn runner(&self, token: &str) -> tokio::process::Child {
        let dir = self.dir.path();
        std::fs::write(dir.join("token"), format!("{token}\n")).unwrap();
        tokio::process::Command::new(env!("CARGO_BIN_EXE_zuis-runner"))
            .env_clear()
            .env("HOME", dir.join("user"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("ZUIS_BOT", "bot-a")
            .env("ZUIS_HOME", dir.join("zuis-home"))
            .env("ZUIS_RUNTIME_DIR", self.run_dir())
            .env("ZUIS_TOKEN_FILE", dir.join("token"))
            .env("ZUIS_NODE_URL", format!("unix:{}", self.socket.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap()
    }
}

async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir(&state).unwrap();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
    let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new())]);
    let base = ProfileBase {
        fixed: builtin_profiles(&kinds).unwrap(),
        kinds,
        user_home: "/srv/user".into(),
    };
    let registry = SqliteRegistry::open(&state, ENGINES, base).await.unwrap();
    for bot in ["bot-a", "bot-b"] {
        registry
            .save(&Binding {
                bot: name(bot),
                profile: ProfileName::new("claude").unwrap(),
                home: "/srv/x".into(),
                kind: KindName("claude-code".into()),
                agent: AgentBinding::Terminal(TerminalBinding {
                    engine: ENGINES[0],
                    label: BotLabel(format!("zuis-{bot}-0a1b2c3d")),
                    expect_process: "claude".into(),
                    config_dir: Some(ConfigDir {
                        path: "/srv/c".into(),
                        explicit: true,
                    }),
                    agent_session: None,
                }),
                runtime: zuis_core::RuntimeName::new("docker"),
                boxed: None,
                lifecycle: Lifecycle::Started,
                while_working: Default::default(),
                can_steer: None,
                agent_seen: false,
                started_at: None,
                epoch: 1,
                created_at: Timestamp::from_unix_timestamp(1_800_000_000).unwrap(),
                last_active_at: None,
            })
            .unwrap();
    }
    let tokens = Arc::new(registry.runner_tokens());
    let hub = RunnerHub::new(Timing::default());
    let sends = Arc::new(Sends::default());
    hub.set_sender(sends.clone());
    let listener = RunnerListener::bind(&state).unwrap();
    let socket = listener.path().to_owned();
    let serving = tokio::spawn(listener.serve(hub.clone(), tokens.clone()));
    Rig {
        dir,
        _registry: registry,
        tokens,
        hub,
        sends,
        socket,
        state,
        serving,
    }
}

async fn token(rig: &Rig) -> String {
    rig.tokens
        .issue(&name("bot-a"))
        .await
        .unwrap()
        .expose()
        .to_owned()
}

async fn up(rig: &Rig) -> tokio::process::Child {
    let bot = name("bot-a");
    let token = token(rig).await;
    rig.hub.arm(&bot);
    let child = rig.runner(&token);
    assert!(
        rig.hub.wait_hello(&bot, Duration::from_secs(10)).await,
        "the runner said no hello"
    );
    child
}

#[tokio::test]
async fn the_runner_makes_the_home_and_the_node_reads_it_through_the_runner() {
    let rig = rig().await;
    let _child = up(&rig).await;
    let bot = name("bot-a");
    let made = rig
        .hub
        .provision(
            &bot,
            ProvisionReq {
                home: None,
                instruction_file: "CLAUDE.md".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(Path::new(&made.home), rig.home());
    assert!(rig.home().join(".git").is_dir());
    // Once: a home with files is not made again.
    assert!(
        rig.hub
            .provision(
                &bot,
                ProvisionReq {
                    home: None,
                    instruction_file: "CLAUDE.md".into(),
                },
            )
            .await
            .is_err()
    );
    let files = rig.hub.files(&bot);
    let text = files
        .read(&rig.home().join("CLAUDE.md"), 0, 1 << 20)
        .await
        .unwrap();
    assert_eq!(text, std::fs::read(rig.home().join("CLAUDE.md")).unwrap());
    assert_eq!(
        files.stat(&rig.home().join("nothing")).await.unwrap_err(),
        FilesError::NotFound
    );
    let listed = files.list(&rig.home()).await.unwrap();
    assert!(listed.iter().any(|e| e.name == "CLAUDE.md"));
    // The setup of the agent, at every start.
    rig.hub
        .prepare(
            &bot,
            PrepareReq {
                config_dir: Some(rig.dir.path().join("agent").display().to_string()),
                seed_claude_onboarding: Some(
                    rig.dir
                        .path()
                        .join("agent/.claude.json")
                        .display()
                        .to_string(),
                ),
                trust: None,
            },
        )
        .await
        .unwrap();
    // The readers run in the runner; this bot has no conversations yet.
    let kind: Arc<dyn AgentKind> = Arc::new(ClaudeCode::new());
    let store = rig
        .hub
        .sessions(&bot, &kind, rig.home().join("hooks.jsonl"))
        .expect("a reader");
    let at = Where {
        config_dir: None,
        home: &rig.home(),
        files: &*files,
    };
    assert!(store.list(at).await.is_empty());
}

#[tokio::test]
async fn without_herdr_the_terminal_says_so_and_does_not_hang() {
    let rig = rig().await;
    let _child = up(&rig).await;
    let engine = rig.hub.engine(&name("bot-a"));
    let started = std::time::Instant::now();
    match engine.check().await {
        Err(EngineError::Unavailable(_) | EngineError::NoServer(_)) => {}
        other => panic!("{other:?}"),
    }
    assert!(started.elapsed() < Duration::from_secs(4));
}

async fn post(socket: &Path, path: &str, body: &str) -> String {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut got))
        .await
        .unwrap()
        .unwrap();
    String::from_utf8_lossy(&got).into_owned()
}

/// `zuis send` of the bot: through the runner's socket, to the node, as the bot.
#[tokio::test]
async fn a_send_through_the_runner_reaches_the_node_as_its_bot() {
    let rig = rig().await;
    let _child = up(&rig).await;
    let answer = post(
        &rig.run_dir().join("runner.sock"),
        "/v1/bots/bot-b/messages",
        r#"{"text":"hi","from_bot":"bot-b"}"#,
    )
    .await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    // The runner takes the text only: the sender is the bot of the connection.
    assert_eq!(
        *rig.sends.0.lock().unwrap(),
        [("bot-a".to_owned(), "bot-b".to_owned(), "hi".to_owned())]
    );
}

/// A start makes a new token: a runner that has the old one is not let in, and
/// one that has the new one is.
#[tokio::test]
async fn a_runner_with_the_old_token_never_joins_and_one_with_the_new_does() {
    let rig = rig().await;
    let bot = name("bot-a");
    let old = token(&rig).await;
    let new = token(&rig).await;
    rig.hub.arm(&bot);
    let stale = rig.runner(&old);
    assert!(!rig.hub.wait_hello(&bot, Duration::from_secs(2)).await);
    assert!(!rig.hub.connected(&bot));
    drop(stale);
    let _fresh = rig.runner(&new);
    assert!(rig.hub.wait_hello(&bot, Duration::from_secs(10)).await);
    assert!(rig.hub.connected(&bot));
}

/// zuisd stops and starts again: the runner finds the new one by itself, with
/// the token it has, and the new node counts the first hello as a gap.
#[tokio::test]
async fn a_runner_joins_again_after_the_node_restarts() {
    let mut rig = rig().await;
    let _child = up(&rig).await;
    let bot = name("bot-a");
    assert_eq!(rig.hub.gaps(&bot), 1);
    // The node goes: its connections end with it.
    rig.serving.abort();
    let _ = (&mut rig.serving).await;
    // A new node on the same state: the tokens are kept, the hub is new.
    let hub = RunnerHub::new(Timing::default());
    hub.set_sender(rig.sends.clone());
    let listener = RunnerListener::bind(&rig.state).unwrap();
    assert_eq!(listener.path(), rig.socket);
    rig.serving = tokio::spawn(listener.serve(hub.clone(), rig.tokens.clone()));
    hub.arm(&bot);
    assert!(
        hub.wait_hello(&bot, Duration::from_secs(10)).await,
        "the runner did not come back"
    );
    assert!(hub.connected(&bot));
    // A node that has just started knows nothing of what the runner numbered.
    assert_eq!(hub.gaps(&bot), 1);
}
