//! Tests against a real Docker. Off unless `ZUIS_TEST_DOCKER=1`. They touch only containers,
//! volumes and images whose names start with `zuis-test-`, and remove the containers and volumes
//! they made. The images come from `docker/runtime` (see the Dockerfiles there):
//!
//! - `ZUIS_TEST_IMAGE`: the test image (the base plus a fake agent), e.g. `zuis-test-runtime:1`.
//! - `ZUIS_TEST_NAMED_IMAGE`: the same, with its `USER` given by name (`USER zuis`).
//! - `ZUIS_TEST_BASE`: the base image, which has no agent, e.g. `zuis-test-base:1`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use zuis_core::terminal::{
    AgentKind, BotLabel, EngineError, EngineInfo, EngineKind, Found, NoEngine, SessionRef,
    SessionSpec, SessionStore, TerminalEngine,
};
use zuis_core::{
    BotFiles, BotName, BotRef, CoreError, NewBot, NoFiles, ProfileName, RunnerToken, Runtime,
    StartContext,
};
use zuis_docker::{DockerConfig, DockerRuntime, RunnerLink};
use zuis_runner_proto::calls::{PrepareReq, PrepareRes, ProvisionReq, ProvisionRes};

const PREFIX: &str = "zuis-test-real-";

fn on() -> bool {
    std::env::var("ZUIS_TEST_DOCKER").is_ok_and(|v| v == "1")
}

fn image_var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} names a zuis-test- image"))
}

/// A link of which the runner always says hello. The node side, and so the terminal of the
/// container, is not part of these tests: they look at the container (its mounts, user, files and
/// credentials). The terminal through the real runner is tested in `zuis-server`
/// (`tests/docker_real.rs`), which has the real node; `zuis-docker` cannot use it.
struct Hello;

/// The engine of that link: nothing in these tests asks it for a pane. A start asks it to bring
/// its server up, which here is a no-op.
struct NoPanes(NoEngine);

#[async_trait]
impl TerminalEngine for NoPanes {
    fn kind(&self) -> EngineKind {
        self.0.kind()
    }
    async fn ensure_running(&self) -> Result<(), EngineError> {
        Ok(())
    }
    async fn check(&self) -> Result<EngineInfo, EngineError> {
        self.0.check().await
    }
    async fn find(&self, l: &BotLabel) -> Result<Vec<Found>, EngineError> {
        self.0.find(l).await
    }
    async fn start_session(&self, s: &SessionSpec) -> Result<Found, EngineError> {
        self.0.start_session(s).await
    }
    async fn stop_session(&self, s: &SessionRef) -> Result<(), EngineError> {
        self.0.stop_session(s).await
    }
    async fn submit(&self, s: &SessionRef, t: &str) -> Result<(), EngineError> {
        self.0.submit(s, t).await
    }
    async fn send_keys(&self, s: &SessionRef, i: &[zuis_core::Input]) -> Result<(), EngineError> {
        self.0.send_keys(s, i).await
    }
    async fn resize(&self, s: &SessionRef, z: zuis_core::PaneSize) -> Result<(), EngineError> {
        self.0.resize(s, z).await
    }
    async fn peek(
        &self,
        s: &SessionRef,
        r: &zuis_core::ScreenRequest,
    ) -> Result<zuis_core::ScreenText, EngineError> {
        self.0.peek(s, r).await
    }
}

#[async_trait]
impl RunnerLink for Hello {
    fn arm(&self, _bot: &BotName) {}
    async fn wait_hello(&self, _bot: &BotName, _wait: Duration) -> bool {
        true
    }
    async fn provision(&self, _b: &BotName, _r: ProvisionReq) -> Result<ProvisionRes, CoreError> {
        Ok(ProvisionRes {
            home: "/home/zuis/.zuis/node/bots/alice".into(),
        })
    }
    async fn prepare(&self, _bot: &BotName, _req: PrepareReq) -> Result<PrepareRes, CoreError> {
        Ok(PrepareRes::default())
    }
    fn engine(&self, _bot: &BotName) -> Arc<dyn TerminalEngine> {
        Arc::new(NoPanes(NoEngine("not part of this test".into())))
    }
    fn files(&self, _bot: &BotName) -> Arc<dyn BotFiles> {
        Arc::new(NoFiles)
    }
    fn sessions(
        &self,
        _bot: &BotName,
        _kind: &Arc<dyn AgentKind>,
        _hook_log: PathBuf,
    ) -> Option<Arc<dyn SessionStore>> {
        None
    }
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

/// Removes what the test made, by the prefix, also when the test fails.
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

struct Real {
    rt: DockerRuntime,
    state: tempfile::TempDir,
    boxed: String,
    _clean: Clean,
}

fn bot() -> BotName {
    BotName::new("alice").unwrap()
}

fn label() -> BotLabel {
    BotLabel("zuis-alice-abcd1234".into())
}

async fn real(image: &str) -> Real {
    let state = tempfile::tempdir().unwrap();
    std::fs::set_permissions(state.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let cfg = DockerConfig {
        prefix: Some(PREFIX.into()),
        image: Some(image.into()),
        ..DockerConfig::default()
    };
    let uid = unsafe { libc::geteuid() };
    let rt = DockerRuntime::new(cfg, uid, state.path().to_owned(), Arc::new(Hello)).await;
    let (b, l) = (bot(), label());
    let made = rt
        .provision(&NewBot {
            bot: &b,
            home: None,
            label: Some(&l),
            instruction_file: "CLAUDE.md",
        })
        .await
        .expect("provision");
    Real {
        rt,
        state,
        boxed: made.boxed.unwrap(),
        _clean: Clean,
    }
}

impl Real {
    fn bot_ref<'a>(&'a self, b: &'a BotName, l: &'a BotLabel, h: &'a Path) -> BotRef<'a> {
        BotRef {
            bot: b,
            label: l,
            engine: EngineKind("herdr"),
            home: h,
            config_dir: None,
            boxed: Some(&self.boxed),
        }
    }

    async fn start(&self) -> Result<(), CoreError> {
        let (b, l) = (bot(), label());
        let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
        let ctx = StartContext {
            runner_token: Some(RunnerToken::new("real-test-runner-token")),
            profile: Some(ProfileName::new("claude").unwrap()),
            ..StartContext::default()
        };
        self.rt.start(&self.bot_ref(&b, &l, &home), &ctx).await
    }

    /// The exit code of a command run in the container.
    fn sh(&self, script: &str) -> (bool, String) {
        docker(&["exec", &self.boxed, "sh", "-c", script])
    }
}

#[tokio::test]
async fn a_fresh_volume_finds_the_agent_on_the_path_at_its_first_start() {
    if !on() {
        return;
    }
    let r = real(&image_var("ZUIS_TEST_IMAGE")).await;
    r.start().await.expect("start");
    let (ok, out) = r.sh("command -v claude && test -x /home/zuis/.local/bin/claude");
    assert!(ok, "{out}");
    // The volume is the home: it holds what the image kept there.
    let (ok, out) = r.sh("mount | grep -q ' /home/zuis ' && echo vol");
    assert!(ok, "{out}");
    // The image's user, not root, and no capabilities.
    let (_, id) = r.sh("id -u");
    assert_eq!(id.trim(), "1000");
    let (_, caps) = r.sh("grep CapEff /proc/self/status");
    assert!(caps.contains("0000000000000000"), "{caps}");
}

// @proves container-host.hardening-in-a-real-container (docker)
#[tokio::test]
async fn a_real_container_has_no_capabilities_and_no_new_privileges() {
    if !on() {
        return;
    }
    let r = real(&image_var("ZUIS_TEST_IMAGE")).await;
    r.start().await.expect("start");
    // The first process of the container, and a process of an exec.
    for file in ["/proc/1/status", "/proc/self/status"] {
        let (ok, status) = r.sh(&format!("cat {file}"));
        assert!(ok, "{status}");
        let field = |name: &str| -> Vec<&str> {
            status
                .lines()
                .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
                .unwrap_or_else(|| panic!("no {name} in {file}: {status}"))
                .split_whitespace()
                .collect()
        };
        for set in ["CapInh", "CapPrm", "CapEff", "CapBnd", "CapAmb"] {
            assert_eq!(field(set), ["0000000000000000"], "{set} of {file}");
        }
        assert_eq!(field("NoNewPrivs"), ["1"], "{file}");
        // Real, effective, saved and file system uid.
        let uid = field("Uid");
        assert_eq!(uid.len(), 4, "{file}");
        assert!(uid.iter().all(|u| *u != "0"), "{uid:?} of {file}");
    }
}

/// Run in the container with a port of the node. It says what a connection to
/// that port of its own loopback gets, after the same probe has reached a
/// listener of its own. Anything but a connection or a refusal is an error.
const LOOPBACK_PROBE: &str = r#"
import socket, sys

def probe(port):
    s = socket.socket()
    s.settimeout(5)
    try:
        s.connect(("127.0.0.1", port))
        return "reached"
    except ConnectionRefusedError:
        return "refused"
    finally:
        s.close()

own = socket.socket()
own.bind(("127.0.0.1", 0))
own.listen()
print("own", probe(own.getsockname()[1]))
print("node", probe(int(sys.argv[1])))
"#;

// @proves container-host.node-loopback (docker)
#[tokio::test]
async fn the_loopback_of_the_node_cannot_be_reached_from_a_container() {
    if !on() {
        return;
    }
    let node = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = node.local_addr().expect("address").port();
    std::net::TcpStream::connect(("127.0.0.1", port)).expect("the listener is up");
    let r = real(&image_var("ZUIS_TEST_IMAGE")).await;
    r.start().await.expect("start");

    let (ok, out) = docker(&[
        "exec",
        &r.boxed,
        "python3",
        "-c",
        LOOPBACK_PROBE,
        &port.to_string(),
    ]);
    assert!(ok, "the probe ran: {out}");
    assert_eq!(out, "own reached\nnode refused\n");
}

#[tokio::test]
async fn an_image_without_the_agent_is_named_in_the_error() {
    if !on() {
        return;
    }
    let base = image_var("ZUIS_TEST_BASE");
    let r = real(&base).await;
    r.start()
        .await
        .expect("the container starts without an agent");
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    let e =
        r.rt.check_command(&r.bot_ref(&b, &l, &home), "claude")
            .await
            .expect_err("claude is not in the base image");
    assert!(
        e.message.contains("`claude`") && e.message.contains(&base),
        "{}",
        e.message
    );
    let (_, state) = docker(&["inspect", "-f", "{{.State.Running}}", &r.boxed]);
    assert_eq!(state.trim(), "false", "the container was stopped");
}

// @proves container-host.mounts (docker)
#[tokio::test]
async fn the_node_folder_and_the_tokens_are_under_the_tmpfs_and_read_only() {
    if !on() {
        return;
    }
    let r = real(&image_var("ZUIS_TEST_IMAGE")).await;
    // What the node's listener makes: a socket in the folder that is mounted.
    let folder = zuis_runner_proto::paths::node_folder(r.state.path());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    let socket = folder.join("node.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o666)).unwrap();
    // The runner in the container connects too: the node's side takes every connection.
    std::thread::spawn(move || for _ in listener.incoming() {});
    r.start().await.expect("start");

    let (ok, out) = r.sh("mount | grep ' /run/zuis ' | grep -q tmpfs");
    assert!(ok, "/run/zuis is a tmpfs: {out}");
    let (ok, out) = r.sh("test -S /run/zuis/node/node.sock");
    assert!(ok, "the runner sees the node's socket: {out}");
    let (ok, out) = r.sh("test -s /run/zuis/tokens/zuis-alice-abcd1234");
    assert!(ok, "the runner sees its token: {out}");
    let (ok, _) = r.sh("touch /run/zuis/node/x");
    assert!(!ok, "the node folder is read-only");
    let (ok, _) = r.sh("touch /run/zuis/tokens/x");
    assert!(!ok, "the token folder is read-only");
    // A connection through the read-only mount works.
    let (ok, out) = r.sh("python3 -c \"import socket; s=socket.socket(socket.AF_UNIX); s.connect('/run/zuis/node/node.sock')\"");
    assert!(ok, "connect through the read-only mount: {out}");
}

// @proves credentials.file-not-env (docker)
#[tokio::test]
async fn a_credential_is_in_the_container_as_a_file_and_nowhere_in_its_settings() {
    if !on() {
        return;
    }
    const VALUE: &str = "REAL-TEST-CREDENTIAL-8f3a91c2";
    let r = real(&image_var("ZUIS_TEST_IMAGE")).await;
    let dir = r.state.path().join("secrets/claude");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("claude-oauth-token");
    std::fs::write(&file, VALUE).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    r.start().await.expect("start");

    let (ok, out) = r.sh(&format!("grep -q {VALUE} /run/secrets/claude-oauth-token"));
    assert!(ok, "the agent's shell can read the file: {out}");
    let (ok, inspect) = docker(&["inspect", &r.boxed]);
    assert!(ok);
    assert!(!inspect.contains(VALUE), "the value is in docker inspect");
    assert!(inspect.contains("/run/secrets"), "the folder is mounted");
    let (_, env) = docker(&["inspect", "-f", "{{json .Config.Env}}", &r.boxed]);
    assert!(!env.contains("CLAUDE_CODE_OAUTH_TOKEN"), "{env}");
    // The runner's process holds no credential in its environment either.
    let (_, environ) = r.sh("tr '\\0' '\\n' < /proc/1/environ");
    assert!(
        !environ.contains(VALUE) && !environ.contains("OAUTH"),
        "{environ}"
    );
}

#[tokio::test]
async fn stop_start_and_destroy_keep_the_volume_and_leave_other_containers_alone() {
    if !on() {
        return;
    }
    let r = real(&image_var("ZUIS_TEST_IMAGE")).await;
    r.start().await.expect("start");
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    let bot_ref = r.bot_ref(&b, &l, &home);
    r.sh("echo kept > /home/zuis/kept");
    r.rt.stop(&bot_ref).await.expect("stop");
    let (_, running) = docker(&["inspect", "-f", "{{.State.Running}}", &r.boxed]);
    assert_eq!(running.trim(), "false");
    r.start().await.expect("start again");
    let (ok, out) = r.sh("cat /home/zuis/kept");
    assert!(
        ok && out.trim() == "kept",
        "the home survived a stop: {out}"
    );
    r.rt.destroy(&bot_ref).await.expect("destroy");
    let (gone, _) = docker(&["container", "inspect", &r.boxed]);
    assert!(!gone, "the container is removed");
    let (vol, _) = docker(&["volume", "inspect", &r.boxed]);
    assert!(vol, "the volume stays (DOCKER-1)");
}

// @proves container-host.image-user-unrun (docker)
#[tokio::test]
async fn an_image_whose_user_is_a_name_is_resolved_from_its_own_files() {
    if !on() {
        return;
    }
    let named = image_var("ZUIS_TEST_NAMED_IMAGE");
    let (_, config_user) = docker(&["image", "inspect", "-f", "{{.Config.User}}", &named]);
    assert_eq!(config_user.trim(), "zuis", "the image has its user by name");
    let r = real(&named).await;
    // The uid is known from the image's /etc/passwd before anything started: no uid unknown.
    let run_as = r.rt.run_as();
    assert_eq!(run_as.uid, Some(1000));
    assert_eq!(run_as.same_user, Some(unsafe { libc::geteuid() } == 1000));
    // The container that read the files is gone, and nothing was left of it.
    let (_, names) = docker(&["ps", "-a", "--format", "{{.Names}}"]);
    assert!(
        !names
            .lines()
            .any(|n| n.starts_with(&format!("{PREFIX}probe-"))),
        "{names}"
    );
    // The credential is 0600 in the container (the bind of a private file of zuisd's own uid)
    // and owned by the container's user.
    let dir = r.state.path().join("secrets/claude");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("claude-oauth-token");
    std::fs::write(&file, "REAL-TEST-CREDENTIAL-named").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    r.start().await.expect("start");
    let (ok, out) = r.sh("stat -c '%a %U' /run/secrets/claude-oauth-token");
    assert!(ok, "{out}");
    if unsafe { libc::geteuid() } == 1000 {
        assert_eq!(out.trim(), "600 zuis");
    }
    let (_, names) = docker(&["ps", "-a", "--format", "{{.Names}}"]);
    assert_eq!(
        names.lines().filter(|n| n.starts_with(PREFIX)).count(),
        1,
        "only the bot's container: {names}"
    );
}
