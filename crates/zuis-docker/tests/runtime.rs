mod fake_docker;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fake_docker::FakeDocker;
use serde_json::json;
use zuis_core::terminal::{
    AgentKind, BotLabel, EngineKind, NoEngine, SessionStore, TerminalEngine,
};
use zuis_core::{
    Availability, BotFiles, BotName, BotRef, CoreError, ErrorCode, NewBot, NoFiles, RunnerToken,
    Runtime, RuntimeStatus, StartContext,
};
use zuis_docker::{DockerConfig, DockerRuntime, RunnerLink};
use zuis_runner_proto::calls::{PrepareReq, ProvisionReq, ProvisionRes};

const ME: u32 = 1000;

/// A runner link that records what it is asked, and whether the runner says hello.
struct FakeLink {
    hello: Mutex<bool>,
    calls: Mutex<Vec<String>>,
    /// The number of container starts the fake Docker had seen when `arm` was called.
    starts_at_arm: Mutex<Option<usize>>,
    docker: Arc<Mutex<fake_docker::Model>>,
    prepared: Mutex<Vec<PrepareReq>>,
    provisioned: Mutex<Vec<ProvisionReq>>,
    /// Why no runner can connect, when the node has no socket for them.
    off: Mutex<Option<String>>,
}

impl FakeLink {
    fn new(docker: &FakeDocker) -> Arc<Self> {
        Arc::new(Self {
            hello: Mutex::new(true),
            calls: Mutex::default(),
            starts_at_arm: Mutex::default(),
            docker: docker.model.clone(),
            prepared: Mutex::default(),
            provisioned: Mutex::default(),
            off: Mutex::default(),
        })
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl RunnerLink for FakeLink {
    fn runner_unavailable(&self) -> Option<String> {
        self.off.lock().unwrap().clone()
    }
    fn arm(&self, _bot: &BotName) {
        let n = self
            .docker
            .lock()
            .unwrap()
            .log
            .iter()
            .filter(|r| r.path.ends_with("/start"))
            .count();
        *self.starts_at_arm.lock().unwrap() = Some(n);
        self.calls.lock().unwrap().push("arm".into());
    }
    async fn wait_hello(&self, _bot: &BotName, _wait: Duration) -> bool {
        self.calls.lock().unwrap().push("wait_hello".into());
        *self.hello.lock().unwrap()
    }
    async fn provision(
        &self,
        _bot: &BotName,
        req: ProvisionReq,
    ) -> Result<ProvisionRes, CoreError> {
        self.calls.lock().unwrap().push("provision".into());
        let home = req.home.clone().unwrap_or_default();
        self.provisioned.lock().unwrap().push(req);
        Ok(ProvisionRes { home })
    }
    async fn prepare(&self, _bot: &BotName, req: PrepareReq) -> Result<(), CoreError> {
        self.calls.lock().unwrap().push("prepare".into());
        self.prepared.lock().unwrap().push(req);
        Ok(())
    }
    fn engine(&self, _bot: &BotName) -> Arc<dyn TerminalEngine> {
        Arc::new(NoEngine("a fake link".into()))
    }
    fn files(&self, _bot: &BotName) -> Arc<dyn BotFiles> {
        Arc::new(NoFiles)
    }
    fn sessions(
        &self,
        bot: &BotName,
        kind: &Arc<dyn AgentKind>,
        hook_log: PathBuf,
    ) -> Option<Arc<dyn SessionStore>> {
        self.calls.lock().unwrap().push(format!(
            "sessions {bot} {} {}",
            kind.name(),
            hook_log.display()
        ));
        None
    }
}

struct World {
    docker: FakeDocker,
    link: Arc<FakeLink>,
    rt: DockerRuntime,
    state: tempfile::TempDir,
}

async fn world() -> World {
    let docker = FakeDocker::start().await;
    docker.add_image("zuis-test-user:1", "sha256:one", "1000:1000");
    docker.model.lock().unwrap().info =
        json!({ "SecurityOptions": [], "Runtimes": { "runc": {} } });
    let link = FakeLink::new(&docker);
    let state = tempfile::tempdir().unwrap();
    std::fs::set_permissions(state.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let rt = make(
        &docker,
        state.path(),
        link.clone(),
        Some("zuis-test-user:1"),
    )
    .await;
    World {
        docker,
        link,
        rt,
        state,
    }
}

async fn make(
    docker: &FakeDocker,
    state: &Path,
    link: Arc<FakeLink>,
    image: Option<&str>,
) -> DockerRuntime {
    let cfg = DockerConfig {
        host: Some(format!("unix://{}", docker.socket().display())),
        prefix: Some("zuis-test-".into()),
        image: image.map(str::to_owned),
        ..DockerConfig::default()
    };
    DockerRuntime::new(cfg, ME, state.to_owned(), link)
        .await
        .with_hello_wait(Duration::from_millis(50))
        .with_reprobe_after(Duration::from_millis(0))
}

fn bot() -> BotName {
    BotName::new("alice").unwrap()
}

fn label() -> BotLabel {
    BotLabel("zuis-alice-abcd1234".into())
}

async fn create(w: &World) -> String {
    let (b, l) = (bot(), label());
    let made =
        w.rt.provision(&NewBot {
            bot: &b,
            home: None,
            label: Some(&l),
            instruction_file: "CLAUDE.md",
        })
        .await
        .unwrap();
    assert_eq!(made.home, PathBuf::from("/home/zuis/.zuis/node/bots/alice"));
    made.boxed.unwrap()
}

fn with<R>(boxed: &str, f: impl FnOnce(&BotRef<'_>) -> R) -> R {
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    f(&BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some(boxed),
    })
}

fn ctx() -> StartContext {
    StartContext {
        runner_token: Some(RunnerToken::new("tok-secret-value")),
    }
}

async fn start(w: &World, boxed: &str) -> Result<(), CoreError> {
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some(boxed),
    };
    w.rt.start(&r, &ctx()).await
}

async fn status(w: &World, boxed: &str) -> RuntimeStatus {
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some(boxed),
    };
    w.rt.status(&r).await
}

#[tokio::test]
async fn create_makes_a_labelled_volume_and_keeps_the_box_name() {
    let w = world().await;
    let boxed = create(&w).await;
    assert!(boxed.starts_with("zuis-test-box-"));
    let m = w.docker.model.lock().unwrap();
    let labels = &m.volumes[&boxed];
    assert_eq!(labels["zuis.box"], boxed);
    assert_eq!(labels["zuis.bot"], "alice");
    assert_eq!(labels["zuis.label"], "zuis-alice-abcd1234");
    assert_eq!(labels["zuis.prefix"], "zuis-test-");
    assert!(m.containers.is_empty());
}

#[tokio::test]
async fn a_home_cannot_be_given() {
    let w = world().await;
    let (b, l) = (bot(), label());
    let e =
        w.rt.provision(&NewBot {
            bot: &b,
            home: Some("/x".into()),
            label: Some(&l),
            instruction_file: "CLAUDE.md",
        })
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidRequest);
    assert!(w.docker.model.lock().unwrap().volumes.is_empty());
}

#[tokio::test]
async fn the_first_start_makes_the_container_waits_for_hello_then_provisions_then_prepares() {
    let w = world().await;
    let boxed = create(&w).await;
    assert_eq!(status(&w, &boxed).await, RuntimeStatus::Missing);
    start(&w, &boxed).await.unwrap();
    assert_eq!(
        w.link.calls(),
        ["arm", "wait_hello", "provision", "prepare"]
    );
    assert_eq!(
        *w.link.starts_at_arm.lock().unwrap(),
        Some(0),
        "armed before the container started"
    );
    let p = w.link.provisioned.lock().unwrap()[0].clone();
    assert_eq!(
        (p.home.as_deref(), p.instruction_file.as_str()),
        (Some("/home/zuis/.zuis/node/bots/alice"), "CLAUDE.md")
    );
    assert_eq!(status(&w, &boxed).await, RuntimeStatus::Running);
    // The token is in this container's own folder, in a state folder that stays private.
    let tokens = w
        .state
        .path()
        .join("boxes")
        .join(&boxed)
        .join("tokens")
        .join("zuis-alice-abcd1234");
    assert_eq!(std::fs::read_to_string(tokens).unwrap(), "tok-secret-value");
    assert_eq!(
        std::fs::metadata(w.state.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    // The create body is the hardened one, and carries no token.
    let m = w.docker.model.lock().unwrap();
    let spec = m.containers[0].spec.to_string();
    assert!(spec.contains("\"CapDrop\":[\"ALL\"]") && !spec.contains("tok-secret-value"));
}

#[tokio::test]
async fn a_later_start_does_not_provision_again_but_prepares() {
    let w = world().await;
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    with(&boxed, |_| ());
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/h");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some(&boxed),
    };
    w.rt.stop(&r).await.unwrap();
    assert_eq!(status(&w, &boxed).await, RuntimeStatus::Exited);
    w.link.calls.lock().unwrap().clear();
    start(&w, &boxed).await.unwrap();
    assert_eq!(w.link.calls(), ["arm", "wait_hello", "prepare"]);
    let m = w.docker.model.lock().unwrap();
    assert_eq!(m.containers.len(), 1, "the same container is started again");
}

#[tokio::test]
async fn no_hello_in_time_is_start_timeout_and_the_container_is_stopped() {
    let w = world().await;
    let boxed = create(&w).await;
    *w.link.hello.lock().unwrap() = false;
    let e = start(&w, &boxed).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::StartTimeout);
    assert!(!w.docker.model.lock().unwrap().containers[0].running);
    assert!(!w.link.calls().contains(&"provision".to_owned()));
}

#[tokio::test]
async fn another_image_makes_the_container_again_and_keeps_the_volume() {
    let w = world().await;
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/h");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some(&boxed),
    };
    w.rt.stop(&r).await.unwrap();
    w.docker
        .add_image("zuis-test-user:1", "sha256:two", "1000:1000");
    w.docker.model.lock().unwrap().log.clear();
    start(&w, &boxed).await.unwrap();
    let m = w.docker.model.lock().unwrap();
    assert!(
        m.log
            .iter()
            .any(|r| r.method == "DELETE" && r.path.starts_with("/containers/"))
    );
    assert!(
        m.log
            .iter()
            .any(|r| r.method == "POST" && r.path == "/containers/create")
    );
    assert!(
        !m.log
            .iter()
            .any(|r| r.path.starts_with("/volumes") && r.method != "GET")
    );
    assert_eq!(m.containers.len(), 1);
    assert!(m.volumes.contains_key(&boxed));
}

#[tokio::test]
async fn gone_is_a_missing_volume_or_a_container_removed_after_a_start() {
    let w = world().await;
    let boxed = create(&w).await;
    // Never started and no container: not gone.
    assert_eq!(status(&w, &boxed).await, RuntimeStatus::Missing);
    start(&w, &boxed).await.unwrap();
    // Removed outside zuis after a start: gone, and start refuses without making anything.
    w.docker.model.lock().unwrap().containers.clear();
    assert_eq!(status(&w, &boxed).await, RuntimeStatus::Gone);
    w.docker.model.lock().unwrap().log.clear();
    let e = start(&w, &boxed).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::RuntimeGone);
    assert!(e.message.contains(&boxed), "{}", e.message);
    assert!(
        w.docker
            .model
            .lock()
            .unwrap()
            .log
            .iter()
            .all(|r| r.method == "GET")
    );
    // The volume gone too.
    w.docker.model.lock().unwrap().volumes.clear();
    let e = start(&w, &boxed).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::RuntimeGone);
    assert!(e.message.contains("volume"), "{}", e.message);
}

#[tokio::test]
async fn status_only_reads() {
    let w = world().await;
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    w.docker.model.lock().unwrap().log.clear();
    status(&w, &boxed).await;
    let log = w.docker.log();
    assert!(
        !log.is_empty() && log.iter().all(|r| r.method == "GET"),
        "{log:?}"
    );
}

#[tokio::test]
async fn stop_stops_the_container_with_ten_seconds() {
    let w = world().await;
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    w.docker.model.lock().unwrap().log.clear();
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/h");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some(&boxed),
    };
    w.rt.stop(&r).await.unwrap();
    assert!(
        w.docker.log().iter().any(
            |r| r.path.ends_with("/stop") && r.query.get("t").map(String::as_str) == Some("10")
        )
    );
}

#[tokio::test]
async fn destroy_removes_the_container_and_the_folders_and_keeps_the_volume() {
    let w = world().await;
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    w.docker.model.lock().unwrap().log.clear();
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/h");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some(&boxed),
    };
    let note = w.rt.destroy(&r).await.unwrap().unwrap();
    assert!(note.contains(&boxed) && note.contains("kept"), "{note}");
    let m = w.docker.model.lock().unwrap();
    assert!(m.containers.is_empty());
    assert!(m.volumes.contains_key(&boxed));
    assert!(
        !m.log
            .iter()
            .any(|r| r.path.starts_with("/volumes") && r.method != "GET")
    );
    assert!(!w.state.path().join("boxes").join(&boxed).exists());
}

#[tokio::test]
async fn only_what_carries_our_labels_and_prefix_is_touched() {
    let w = world().await;
    let boxed = create(&w).await;
    {
        let mut m = w.docker.model.lock().unwrap();
        let foreign: BTreeMap<String, String> = BTreeMap::from([
            ("zuis.box".into(), "zuis-box-ffffffff".into()),
            ("zuis.bot".into(), "alice".into()),
            ("zuis.label".into(), "zuis-alice-abcd1234".into()),
            ("zuis.prefix".into(), "zuis-".into()),
        ]);
        m.containers.push(fake_docker::Container {
            id: "f".repeat(64),
            name: "zuis-box-ffffffff".into(),
            spec: json!({ "Image": "x", "Labels": foreign }),
            running: true,
            image_id: String::new(),
        });
        m.containers.push(fake_docker::Container {
            id: "e".repeat(64),
            name: "plain".into(),
            spec: json!({ "Image": "x", "Labels": {} }),
            running: true,
            image_id: String::new(),
        });
    }
    // Even a Docker that ignores the filters is not believed: the labels are checked again.
    w.docker.model.lock().unwrap().ignore_filters = true;
    start(&w, &boxed).await.unwrap();
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/h");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some(&boxed),
    };
    w.rt.stop(&r).await.unwrap();
    w.rt.destroy(&r).await.unwrap();
    let m = w.docker.model.lock().unwrap();
    for rec in &m.log {
        assert!(
            !rec.path.contains(&"f".repeat(64)) && !rec.path.contains("zuis-box-ffffffff"),
            "{rec:?}"
        );
        assert!(
            !rec.path.contains(&"e".repeat(64)) && !rec.path.contains("plain"),
            "{rec:?}"
        );
    }
    assert_eq!(
        m.containers.len(),
        2,
        "the two that are not ours are still there, running"
    );
    assert!(m.containers.iter().all(|c| c.running));
}

#[tokio::test]
async fn a_wrong_stored_name_is_dropped_and_the_labels_decide() {
    let w = world().await;
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    assert_eq!(
        status(&w, "zuis-test-box-00000000").await,
        RuntimeStatus::Running
    );
}

#[tokio::test]
async fn without_an_image_the_runtime_is_unavailable_but_there() {
    let docker = FakeDocker::start().await;
    let link = FakeLink::new(&docker);
    let state = tempfile::tempdir().unwrap();
    let rt = make(&docker, state.path(), link, None).await;
    assert_eq!(
        rt.availability(),
        Availability::Unavailable("ZUIS_DOCKER_IMAGE is not set".into())
    );
    assert!(rt.sandboxed());
    let (b, l) = (bot(), label());
    let e = rt
        .provision(&NewBot {
            bot: &b,
            home: None,
            label: Some(&l),
            instruction_file: "CLAUDE.md",
        })
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::RuntimeUnavailable);
    assert_eq!(e.message, "ZUIS_DOCKER_IMAGE is not set");
    let home = PathBuf::from("/h");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some("zuis-test-box-aaaaaaaa"),
    };
    assert_eq!(rt.status(&r).await, RuntimeStatus::Unavailable);
    assert_eq!(
        rt.start(&r, &ctx()).await.unwrap_err().code,
        ErrorCode::RuntimeUnavailable
    );
}

#[tokio::test]
async fn docker_that_comes_up_later_becomes_available_without_a_restart() {
    let docker = FakeDocker::start().await;
    let link = FakeLink::new(&docker);
    let state = tempfile::tempdir().unwrap();
    docker
        .model
        .lock()
        .unwrap()
        .fail
        .insert("GET /version".into(), 500);
    let rt = make(&docker, state.path(), link, Some("zuis-test-user:1")).await;
    docker.add_image("zuis-test-user:1", "sha256:one", "1000:1000");
    assert!(matches!(rt.availability(), Availability::Unavailable(_)));
    docker.model.lock().unwrap().fail.clear();
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/h");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: None,
    };
    assert_eq!(rt.status(&r).await, RuntimeStatus::Gone);
    assert_eq!(rt.availability(), Availability::Available);
    assert_eq!(rt.run_as().uid, Some(1000));
    assert_eq!(rt.run_as().same_user, Some(true));
}

#[tokio::test]
async fn the_hook_log_is_in_zuiss_own_state_in_the_container() {
    let w = world().await;
    let boxed = create(&w).await;
    assert_eq!(
        with(&boxed, |r| w.rt.hook_log_dir(r)),
        PathBuf::from("/home/zuis/.zuis/node/state/sessions")
    );
    assert_eq!(w.rt.name().as_str(), "docker");
    assert_eq!(w.rt.engine_kind(), Some(EngineKind("herdr")));
}

/// The terminal, the files and the readers are the link's, bot by bot: the
/// runtime hands out what the link gives, and tells it where the hook log is.
#[tokio::test]
async fn the_terminal_the_files_and_the_readers_are_the_links() {
    let w = world().await;
    let boxed = create(&w).await;
    let kind: Arc<dyn AgentKind> = Arc::new(zuis_claude::ClaudeCode::new());
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    let r = BotRef {
        bot: &b,
        label: &l,
        engine: EngineKind("herdr"),
        home: &home,
        config_dir: None,
        boxed: Some(&boxed),
    };
    let engine = w.rt.engine(&r).await.unwrap();
    assert!(
        matches!(engine.check().await, Err(zuis_core::terminal::EngineError::Unavailable(m)) if m == "a fake link")
    );
    assert!(w.rt.files(&r).await.is_ok());
    assert!(w.rt.sessions(&r, &kind).await.unwrap().is_none());
    let want = format!(
        "sessions alice claude-code /home/zuis/.zuis/node/state/sessions/{}.jsonl",
        l.0
    );
    assert!(w.link.calls().contains(&want), "{:?}", w.link.calls());
}

/// A container has a runner, which proves itself with a token made at each start.
#[tokio::test]
async fn a_container_has_a_runner() {
    assert!(world().await.rt.has_runner());
}

/// The node has no socket for runners: the runtime says why, and nothing is made.
#[tokio::test]
async fn a_node_with_no_socket_for_runners_makes_the_runtime_unavailable_with_the_reason() {
    let w = world().await;
    assert_eq!(w.rt.availability(), Availability::Available);
    *w.link.off.lock().unwrap() = Some("state/ is not private".into());
    assert_eq!(
        w.rt.availability(),
        Availability::Unavailable("state/ is not private".into())
    );
    let (b, l) = (bot(), label());
    let e =
        w.rt.provision(&NewBot {
            bot: &b,
            home: None,
            label: Some(&l),
            instruction_file: "CLAUDE.md",
        })
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::RuntimeUnavailable);
    assert_eq!(e.message, "state/ is not private");
}
