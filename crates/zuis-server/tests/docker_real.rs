//! The Docker runtime against a real Docker and the real node (the listener and the hub), with
//! the real `zuis-runner` of the test image in the container. Off unless `ZUIS_TEST_DOCKER=1`.
//! Only containers and volumes named `zuis-test-real-...` are made, and they are removed.
//!
//! - `ZUIS_TEST_IMAGE`: the test image (base + fake agent).
//! - `ZUIS_TEST_GAP_IMAGE`: the same, built from a source tree with another version number.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::task::JoinHandle;
use zuis_claude::ClaudeCode;
use zuis_core::terminal::{
    BotLabel, ConfigDir, EngineKind, KindTable, SessionSpec, TerminalBinding, builtin_profiles,
};
use zuis_core::{
    AgentBinding, Binding, BotName, BotRef, BotRegistry, ErrorCode, KindName, Lifecycle, NewBot,
    ProfileName, RunnerTokens, Runtime, ScreenRequest, StartContext, Timestamp, TrustFile,
    TrustFormat,
};
use zuis_docker::{DockerConfig, DockerRuntime};
use zuis_server::registry::{ProfileBase, SqliteRegistry};
use zuis_server::runner::{RunnerHub, RunnerListener, Timing};

const PREFIX: &str = "zuis-test-real-";
const ENGINES: &[EngineKind] = &[EngineKind("herdr")];

fn on() -> bool {
    std::env::var("ZUIS_TEST_DOCKER").is_ok_and(|v| v == "1")
}

fn image(var: &str) -> String {
    std::env::var(var).unwrap_or_else(|_| panic!("{var} names a zuis-test- image"))
}

fn docker(args: &[&str]) -> (bool, String) {
    let out = Command::new("docker").args(args).output().expect("docker");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

/// Removes what a test made, by the prefix, also when it fails.
struct Clean;

impl Drop for Clean {
    fn drop(&mut self) {
        let (_, names) = docker(&["ps", "-a", "--format", "{{.Names}}"]);
        for name in names.lines().filter(|n| n.starts_with(PREFIX)) {
            docker(&["rm", "-f", name]);
        }
        let (_, vols) = docker(&["volume", "ls", "--format", "{{.Name}}"]);
        for name in vols.lines().filter(|n| n.starts_with(PREFIX)) {
            docker(&["volume", "rm", "-f", name]);
        }
    }
}

fn alice() -> BotName {
    BotName::new("alice").unwrap()
}

fn label() -> BotLabel {
    BotLabel("zuis-alice-abcd1234".into())
}

fn binding() -> Binding {
    Binding {
        bot: alice(),
        profile: ProfileName::new("claude").unwrap(),
        home: "/home/zuis/.zuis/node/bots/alice".into(),
        kind: KindName("claude-code".into()),
        agent: AgentBinding::Terminal(TerminalBinding {
            engine: ENGINES[0],
            label: label(),
            expect_process: "claude".into(),
            config_dir: Some(ConfigDir {
                path: "/x".into(),
                explicit: false,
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
    }
}

/// zuisd's side: the state folder, the registry with its tokens, the listener and the hub, and
/// the Docker runtime that uses the hub as its link.
struct Node {
    registry: SqliteRegistry,
    hub: Arc<RunnerHub>,
    rt: DockerRuntime,
    serve: JoinHandle<()>,
}

impl Drop for Node {
    fn drop(&mut self) {
        self.serve.abort();
    }
}

async fn node(state: &Path, image: &str, hello_wait: Duration) -> Node {
    let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new())]);
    let base = ProfileBase {
        fixed: builtin_profiles(&kinds).unwrap(),
        kinds,
        user_home: "/srv/user".into(),
    };
    let registry = SqliteRegistry::open(state, ENGINES, base).await.unwrap();
    registry.save(&binding()).unwrap();
    let tokens = Arc::new(registry.runner_tokens());
    let hub = RunnerHub::new(Timing::default());
    let listener = RunnerListener::bind(state).unwrap();
    let serve = tokio::spawn(listener.serve(hub.clone(), tokens));
    let cfg = DockerConfig {
        prefix: Some(PREFIX.into()),
        image: Some(image.into()),
        ..DockerConfig::default()
    };
    let rt = DockerRuntime::new(
        cfg,
        rustix::process::geteuid().as_raw(),
        state.to_owned(),
        hub.clone(),
    )
    .await
    .with_hello_wait(hello_wait);
    Node {
        registry,
        hub,
        rt,
        serve,
    }
}

fn state_dir(dir: &tempfile::TempDir) -> PathBuf {
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
    state
}

impl Node {
    fn bot_ref<'a>(
        &self,
        b: &'a BotName,
        l: &'a BotLabel,
        home: &'a Path,
        boxed: &'a str,
    ) -> BotRef<'a> {
        BotRef {
            bot: b,
            label: l,
            engine: EngineKind("herdr"),
            home,
            config_dir: None,
            boxed: Some(boxed),
        }
    }

    async fn provision(&self) -> String {
        let (b, l) = (alice(), label());
        self.rt
            .provision(&NewBot {
                bot: &b,
                home: None,
                label: Some(&l),
                instruction_file: "CLAUDE.md",
            })
            .await
            .unwrap()
            .boxed
            .unwrap()
    }

    async fn start(&self, boxed: &str) -> Result<(), zuis_core::CoreError> {
        self.start_trusting(boxed, None).await
    }

    async fn start_trusting(
        &self,
        boxed: &str,
        trust: Option<TrustFile>,
    ) -> Result<(), zuis_core::CoreError> {
        let (b, l) = (alice(), label());
        let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
        let tokens = self.registry.runner_tokens();
        let token = tokens.issue(&b).await.unwrap();
        let ctx = StartContext {
            runner_token: Some(token),
            profile: Some(ProfileName::new("claude").unwrap()),
            trust,
            ..StartContext::default()
        };
        self.rt
            .start(&self.bot_ref(&b, &l, &home, boxed), &ctx)
            .await
    }

    async fn connected(&self, within: Duration) -> bool {
        let end = Instant::now() + within;
        while Instant::now() < end {
            if self.hub.connected(&alice()) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        false
    }
}

fn put_token(state: &Path) {
    let dir = state.join("secrets/claude");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("claude-oauth-token");
    std::fs::write(&file, "REAL-NODE-TEST-VALUE").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
}

#[tokio::test]
async fn the_real_runner_says_hello_and_the_seed_merges_without_touching_other_keys() {
    if !on() {
        return;
    }
    let _clean = Clean;
    let dir = tempfile::tempdir().unwrap();
    let state = state_dir(&dir);
    put_token(&state);
    let n = node(&state, &image("ZUIS_TEST_IMAGE"), Duration::from_secs(60)).await;
    let boxed = n.provision().await;
    n.start(&boxed)
        .await
        .expect("the first start: hello, provision, prepare");
    assert!(n.hub.connected(&alice()));
    // Provisioned: the bot's home is made inside the container, with its instruction file.
    let (ok, out) = docker(&[
        "exec",
        &boxed,
        "sh",
        "-c",
        "ls /home/zuis/.zuis/node/bots/alice",
    ]);
    assert!(ok, "{out}");
    // The seed on a fresh home: only the one key.
    let read = || docker(&["exec", &boxed, "cat", "/home/zuis/.claude.json"]).1;
    let first: serde_json::Value =
        serde_json::from_str(&read()).unwrap_or_else(|_| panic!("{}", read()));
    assert_eq!(first["hasCompletedOnboarding"], true);
    // The user's other keys, then a restart: they survive, and nothing about trust is written.
    let theirs = r#"{"theme":"dark","numStartups":3,"projects":{"/work":{"hasTrustDialogAccepted":false,"allowedTools":["x"]}}}"#;
    let (ok, out) = docker(&[
        "exec",
        &boxed,
        "sh",
        "-c",
        &format!("printf '%s' '{theirs}' > /home/zuis/.claude.json"),
    ]);
    assert!(ok, "{out}");
    let (b, l) = (alice(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    n.rt.stop(&n.bot_ref(&b, &l, &home, &boxed)).await.unwrap();
    n.start(&boxed).await.expect("the second start");
    let merged: serde_json::Value =
        serde_json::from_str(&read()).unwrap_or_else(|_| panic!("{}", read()));
    let mut expect: serde_json::Value = serde_json::from_str(theirs).unwrap();
    expect["hasCompletedOnboarding"] = true.into();
    expect["lastOnboardingVersion"] = merged["lastOnboardingVersion"].clone();
    assert!(merged["lastOnboardingVersion"].is_string());
    assert_eq!(
        merged, expect,
        "other keys kept, only the one key added, no trust key"
    );
    assert!(
        !read().contains("\"/home/zuis/.zuis/node/bots/alice\""),
        "the bot's folder is not trusted"
    );
    // The credential value is in no file the runner wrote there.
    let (_, grep) = docker(&[
        "exec",
        &boxed,
        "sh",
        "-c",
        "grep -rl REAL-NODE-TEST-VALUE /home/zuis 2>/dev/null; true",
    ]);
    assert!(grep.trim().is_empty(), "{grep}");
}

// @ref SERVER-11, Auto trust: the runner writes it in the volume, and where zuis hands in
// no token it adds nothing else.
#[tokio::test]
async fn the_real_runner_records_the_trust_in_the_volume() {
    if !on() {
        return;
    }
    let _clean = Clean;
    let dir = tempfile::tempdir().unwrap();
    let state = state_dir(&dir);
    let n = node(&state, &image("ZUIS_TEST_IMAGE"), Duration::from_secs(60)).await;
    let boxed = n.provision().await;
    let home = "/home/zuis/.zuis/node/bots/alice";
    let claude = TrustFile {
        path: "/home/zuis/.claude.json".into(),
        format: TrustFormat::Claude,
    };
    n.start_trusting(&boxed, Some(claude)).await.expect("start");
    let read = |file: &str| docker(&["exec", &boxed, "cat", file]).1;
    let text = read("/home/zuis/.claude.json");
    let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|_| panic!("{text}"));
    let expect = serde_json::json!({ "projects": { home: { "hasTrustDialogAccepted": true } } });
    assert_eq!(json, expect);

    let (b, l) = (alice(), label());
    let path = PathBuf::from(home);
    n.rt.stop(&n.bot_ref(&b, &l, &path, &boxed)).await.unwrap();
    let grok = TrustFile {
        path: "/home/zuis/.grok/trusted_folders.toml".into(),
        format: TrustFormat::Grok,
    };
    n.start_trusting(&boxed, Some(grok)).await.expect("start");
    let text = read("/home/zuis/.grok/trusted_folders.toml");
    assert!(
        text.starts_with(&format!("[folders.\"{home}\"]\n")) && text.contains("trusted = true"),
        "{text}"
    );
}

#[tokio::test]
async fn the_runner_connects_again_after_zuisd_restarts() {
    if !on() {
        return;
    }
    let _clean = Clean;
    let dir = tempfile::tempdir().unwrap();
    let state = state_dir(&dir);
    let img = image("ZUIS_TEST_IMAGE");
    let first = node(&state, &img, Duration::from_secs(60)).await;
    let boxed = first.provision().await;
    first.start(&boxed).await.expect("start");
    assert!(first.hub.connected(&alice()));
    // zuisd goes away: the listener, the hub, the registry and the connections end.
    drop(first);
    tokio::time::sleep(Duration::from_millis(500)).await;
    // zuisd again on the same state folder. The container kept running; its runner asks again
    // with the token it already has, which is stored in the database.
    let second = node(&state, &img, Duration::from_secs(60)).await;
    assert!(
        second.connected(Duration::from_secs(90)).await,
        "the runner did not connect to the new node"
    );
    let status = second.hub.status(&alice()).await;
    assert!(status.is_ok(), "{status:?}");
    // The new node finds the container by its labels and can stop it.
    let (b, l) = (alice(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    second
        .rt
        .stop(&second.bot_ref(&b, &l, &home, &boxed))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_runner_of_another_version_is_refused_and_the_start_fails() {
    if !on() {
        return;
    }
    let _clean = Clean;
    let dir = tempfile::tempdir().unwrap();
    let state = state_dir(&dir);
    let n = node(
        &state,
        &image("ZUIS_TEST_GAP_IMAGE"),
        Duration::from_secs(25),
    )
    .await;
    let boxed = n.provision().await;
    let e = n
        .start(&boxed)
        .await
        .expect_err("the runner of another version");
    assert_eq!(e.code, ErrorCode::StartTimeout, "{e:?}");
    assert!(
        e.message.contains("another protocol"),
        "the start error names the reason: {}",
        e.message
    );
    assert!(!n.hub.connected(&alice()));
    let why = n.hub.unavailable(&alice()).expect("the node noted why");
    assert!(why.contains("another protocol"), "{why}");
    let (_, running) = docker(&["inspect", "-f", "{{.State.Running}}", &boxed]);
    assert_eq!(running.trim(), "false", "the container was stopped");
}

#[tokio::test]
async fn a_session_starts_in_the_container_through_the_real_runner_and_its_terminal() {
    if !on() {
        return;
    }
    let _clean = Clean;
    let dir = tempfile::tempdir().unwrap();
    let state = state_dir(&dir);
    let n = node(&state, &image("ZUIS_TEST_IMAGE"), Duration::from_secs(60)).await;
    let boxed = n.provision().await;
    // The start ends with the runner bringing its terminal server up: without that, the
    // session below has no server to ask.
    n.start(&boxed).await.expect("start");
    let (b, l) = (alice(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    let engine =
        n.rt.engine(&n.bot_ref(&b, &l, &home, &boxed))
            .await
            .unwrap();
    let spec = SessionSpec {
        label: l.clone(),
        cwd: "/home/zuis".into(),
        env: vec![],
        env_from_file: vec![],
        argv: vec![
            "sh".into(),
            "-c".into(),
            "echo said-in-the-container; sleep 60".into(),
        ],
    };
    let found = engine
        .start_session(&spec)
        .await
        .expect("the session starts");
    let mut seen = String::new();
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        seen = engine
            .peek(&found.session, &ScreenRequest::text(20))
            .await
            .map(|s| s.text)
            .unwrap_or_default();
        if seen.contains("said-in-the-container") {
            break;
        }
    }
    assert!(seen.contains("said-in-the-container"), "{seen}");
    assert_eq!(engine.find(&l).await.unwrap().len(), 1);
    engine.stop_session(&found.session).await.unwrap();
}
