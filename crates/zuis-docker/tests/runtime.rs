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
    Availability, BotFiles, BotName, BotRef, CoreError, ErrorCode, Leftover, Missing, NewBot,
    NoFiles, RunnerToken, Runtime, RuntimeStatus, StartContext,
};
use zuis_core::{TrustFile, TrustFormat};
use zuis_docker::{DockerConfig, DockerRuntime, RunnerLink};
use zuis_runner_proto::calls::{
    PrepareReq, PrepareRes, ProvisionReq, ProvisionRes, TrustFileFormat, TrustReq,
};

const ME: u32 = 1000;

/// A runner link that records what it is asked, and whether the runner says hello.
struct FakeLink {
    hello: Mutex<bool>,
    refused: Mutex<Option<String>>,
    calls: Arc<Mutex<Vec<String>>>,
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
            refused: Mutex::default(),
            calls: Arc::default(),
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
    fn refusal(&self, _bot: &BotName) -> Option<String> {
        self.refused.lock().unwrap().clone()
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
    async fn prepare(&self, _bot: &BotName, req: PrepareReq) -> Result<PrepareRes, CoreError> {
        self.calls.lock().unwrap().push("prepare".into());
        self.prepared.lock().unwrap().push(req);
        Ok(PrepareRes::default())
    }
    fn engine(&self, _bot: &BotName) -> Arc<dyn TerminalEngine> {
        Arc::new(RecordingEngine(self.calls.clone()))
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

/// The terminal engine of a fake link: it notes that the terminal server was asked to start.
struct RecordingEngine(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl TerminalEngine for RecordingEngine {
    fn kind(&self) -> EngineKind {
        EngineKind("herdr")
    }
    async fn ensure_running(&self) -> Result<(), zuis_core::terminal::EngineError> {
        self.0.lock().unwrap().push("ensure_running".into());
        Ok(())
    }
    async fn check(
        &self,
    ) -> Result<zuis_core::terminal::EngineInfo, zuis_core::terminal::EngineError> {
        NoEngine("a fake link".into()).check().await
    }
    async fn find(
        &self,
        l: &BotLabel,
    ) -> Result<Vec<zuis_core::terminal::Found>, zuis_core::terminal::EngineError> {
        NoEngine("a fake link".into()).find(l).await
    }
    async fn start_session(
        &self,
        s: &zuis_core::terminal::SessionSpec,
    ) -> Result<zuis_core::terminal::Found, zuis_core::terminal::EngineError> {
        NoEngine("a fake link".into()).start_session(s).await
    }
    async fn stop_session(
        &self,
        s: &zuis_core::terminal::SessionRef,
    ) -> Result<(), zuis_core::terminal::EngineError> {
        NoEngine("a fake link".into()).stop_session(s).await
    }
    async fn submit(
        &self,
        s: &zuis_core::terminal::SessionRef,
        t: &str,
    ) -> Result<(), zuis_core::terminal::EngineError> {
        NoEngine("a fake link".into()).submit(s, t).await
    }
    async fn send_keys(
        &self,
        s: &zuis_core::terminal::SessionRef,
        i: &[zuis_core::Input],
    ) -> Result<(), zuis_core::terminal::EngineError> {
        NoEngine("a fake link".into()).send_keys(s, i).await
    }
    async fn resize(
        &self,
        s: &zuis_core::terminal::SessionRef,
        z: zuis_core::PaneSize,
    ) -> Result<(), zuis_core::terminal::EngineError> {
        NoEngine("a fake link".into()).resize(s, z).await
    }
    async fn peek(
        &self,
        s: &zuis_core::terminal::SessionRef,
        r: &zuis_core::ScreenRequest,
    ) -> Result<zuis_core::ScreenText, zuis_core::terminal::EngineError> {
        NoEngine("a fake link".into()).peek(s, r).await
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

/// A world whose image has `user` as its `USER` and, when given, this `/etc/passwd`.
async fn world_with_user(user: &str, passwd: Option<&str>) -> World {
    let docker = FakeDocker::start().await;
    docker.add_image("zuis-test-user:1", "sha256:one", user);
    if let Some(passwd) = passwd {
        docker.add_image_file("zuis-test-user:1", "/etc/passwd", passwd);
        docker.add_image_file("zuis-test-user:1", "/etc/group", "zuis:x:1000:\n");
    }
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

fn token_mode(w: &World, boxed: &str) -> u32 {
    let file = w
        .state
        .path()
        .join("boxes")
        .join(boxed)
        .join("tokens")
        .join("zuis-alice-abcd1234");
    std::fs::metadata(file).unwrap().permissions().mode() & 0o777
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
        profile: Some(zuis_core::ProfileName::new("claude").unwrap()),
        ..StartContext::default()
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
        [
            "arm",
            "wait_hello",
            "provision",
            "prepare",
            "ensure_running"
        ]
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
    assert_eq!(
        w.link.calls(),
        ["arm", "wait_hello", "prepare", "ensure_running"]
    );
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
    assert_eq!(
        status(&w, &boxed).await,
        RuntimeStatus::Gone(Missing::Container)
    );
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
    assert_eq!(
        status(&w, &boxed).await,
        RuntimeStatus::Gone(Missing::Volume)
    );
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
    let left = w.rt.destroy(&r).await.unwrap().unwrap();
    assert_eq!(
        left,
        Leftover {
            name: boxed.clone(),
            kept: true
        }
    );
    assert_eq!(w.rt.kept_name(&r), Some(boxed.clone()));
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
async fn destroy_of_a_bot_whose_volume_is_gone_says_it_was_already_gone() {
    let w = world().await;
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    w.docker.model.lock().unwrap().volumes.clear();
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
    let left = w.rt.destroy(&r).await.unwrap().unwrap();
    assert_eq!(
        left,
        Leftover {
            name: boxed.clone(),
            kept: false
        }
    );
    assert_eq!(left.text(), format!("the volume {boxed} was already gone"));
}

// @proves container-host.labels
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
    assert_eq!(rt.status(&r).await, RuntimeStatus::Gone(Missing::Volume));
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

fn put_secret(state: &Path, profile: &str, file: &str, value: &str) {
    let dir = state.join("secrets").join(profile);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(file);
    std::fs::write(&path, value).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

// @proves bot-bot.own-folders
// @proves credentials.file-not-env
#[tokio::test]
async fn a_credential_is_a_file_in_a_read_only_folder_never_in_the_create_body() {
    let w = world().await;
    put_secret(
        w.state.path(),
        "claude",
        "claude-oauth-token",
        "CRED-VALUE-1",
    );
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    let secrets = w.state.path().join("boxes").join(&boxed).join("secrets");
    assert_eq!(
        std::fs::read_to_string(secrets.join("claude-oauth-token")).unwrap(),
        "CRED-VALUE-1"
    );
    let m = w.docker.model.lock().unwrap();
    let body = m.containers[0].spec.to_string();
    assert!(
        !body.contains("CRED-VALUE-1"),
        "the value is in the create body"
    );
    assert!(body.contains(&format!("{}:/run/secrets:ro", secrets.display())));
    // Nothing in Docker's own records holds it either: not in any request we made.
    assert!(
        m.log
            .iter()
            .all(|r| !r.body.to_string().contains("CRED-VALUE-1"))
    );
    // The onboarding seed is asked for, since a Claude token is handed in.
    assert_eq!(
        w.link
            .prepared
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .seed_claude_onboarding
            .as_deref(),
        Some("/home/zuis/.claude.json"),
        "the default: beside the folder, not in it"
    );
}

#[tokio::test]
async fn the_seed_goes_to_where_the_agent_keeps_its_settings() {
    let w = world().await;
    put_secret(
        w.state.path(),
        "claude",
        "claude-oauth-token",
        "CRED-VALUE-1",
    );
    let boxed = create(&w).await;
    let (b, l) = (bot(), label());
    let home = PathBuf::from("/home/zuis/.zuis/node/bots/alice");
    // The default: the config folder is ~/.claude, its file is ~/.claude.json, and the folder
    // is still the one the runner is told about.
    let default = PathBuf::from("/home/zuis/.claude");
    let explicit = PathBuf::from("/home/zuis/.zuis/node/bots/alice/cfg");
    for (dir, config_explicit, seed) in [
        (&default, false, "/home/zuis/.claude.json"),
        (
            &explicit,
            true,
            "/home/zuis/.zuis/node/bots/alice/cfg/.claude.json",
        ),
    ] {
        let r = BotRef {
            bot: &b,
            label: &l,
            engine: EngineKind("herdr"),
            home: &home,
            config_dir: Some(dir),
            boxed: Some(&boxed),
        };
        let ctx = StartContext {
            config_explicit,
            ..ctx()
        };
        w.rt.start(&r, &ctx).await.unwrap();
        let sent = w.link.prepared.lock().unwrap().last().unwrap().clone();
        assert_eq!(sent.seed_claude_onboarding.as_deref(), Some(seed));
        assert_eq!(sent.config_dir.as_deref(), dir.to_str());
        w.rt.stop(&r).await.unwrap();
    }
}

// @proves credentials.none-no-mount
#[tokio::test]
async fn no_credential_means_no_secrets_mount_and_no_seed() {
    let w = world().await;
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    let m = w.docker.model.lock().unwrap();
    assert!(!m.containers[0].spec.to_string().contains("/run/secrets"));
    assert_eq!(
        w.link
            .prepared
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .seed_claude_onboarding,
        None
    );
}

#[tokio::test]
async fn a_grok_key_is_handed_in_but_does_not_seed_claude() {
    let w = world().await;
    put_secret(w.state.path(), "claude", "xai-api-key", "XAI-VALUE");
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    assert_eq!(
        w.link
            .prepared
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .seed_claude_onboarding,
        None
    );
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
    let env =
        w.rt.agent_env(&r, &zuis_core::ProfileName::new("claude").unwrap())
            .unwrap();
    assert_eq!(
        env.from_files,
        [(
            "XAI_API_KEY".to_owned(),
            "/run/secrets/xai-api-key".to_owned()
        )]
    );
    // Not zuisd's host values: the bot's own `zuis` reaches the runner's socket.
    assert_eq!(
        env.set,
        [
            (
                "ZUIS_URL".to_owned(),
                "unix:/run/zuis/runner.sock".to_owned()
            ),
            ("ZUIS_HOME".to_owned(), "/home/zuis/.zuis".to_owned()),
        ]
    );
}

#[tokio::test]
async fn agent_env_names_the_files_and_a_bots_own_overrides_the_profiles() {
    let w = world().await;
    put_secret(
        w.state.path(),
        "claude",
        "claude-oauth-token",
        "profile-value",
    );
    let boxed = create(&w).await;
    let own = w.state.path().join("secrets/bots/zuis-alice-abcd1234");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("claude-oauth-token"), "own-value").unwrap();
    std::fs::set_permissions(
        own.join("claude-oauth-token"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    start(&w, &boxed).await.unwrap();
    let secrets = w.state.path().join("boxes").join(&boxed).join("secrets");
    assert_eq!(
        std::fs::read_to_string(secrets.join("claude-oauth-token")).unwrap(),
        "own-value"
    );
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
    let env =
        w.rt.agent_env(&r, &zuis_core::ProfileName::new("claude").unwrap())
            .unwrap();
    assert_eq!(
        env.from_files,
        [(
            "CLAUDE_CODE_OAUTH_TOKEN".to_owned(),
            "/run/secrets/claude-oauth-token".to_owned()
        )]
    );
    assert!(!format!("{env:?}").contains("own-value"));
}

// @proves credentials.refused-file
#[tokio::test]
async fn a_credential_others_can_read_stops_the_start_without_printing_it() {
    let w = world().await;
    put_secret(w.state.path(), "claude", "claude-oauth-token", "OPEN-VALUE");
    std::fs::set_permissions(
        w.state.path().join("secrets/claude/claude-oauth-token"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let boxed = create(&w).await;
    let e = start(&w, &boxed).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::StartFailed);
    assert!(
        !e.message.contains("OPEN-VALUE") && e.message.contains("0600"),
        "{}",
        e.message
    );
    assert!(
        w.docker.model.lock().unwrap().containers.is_empty(),
        "no container was made"
    );
}

#[tokio::test]
async fn a_start_whose_agent_is_not_in_the_image_names_the_program_and_the_image() {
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
    w.rt.check_command(&r, "claude").await.unwrap();
    w.docker.model.lock().unwrap().missing.push("claude".into());
    let e = w.rt.check_command(&r, "claude").await.unwrap_err();
    assert_eq!(e.code, ErrorCode::StartFailed);
    assert!(
        e.message.contains("`claude`") && e.message.contains("zuis-test-user:1"),
        "{}",
        e.message
    );
    assert!(
        !w.docker.model.lock().unwrap().containers[0].running,
        "the container is stopped"
    );
}

#[tokio::test]
async fn a_failed_probe_is_asked_again_only_after_ten_seconds() {
    assert_eq!(zuis_docker::REPROBE_AFTER, Duration::from_secs(10));
    let docker = FakeDocker::start().await;
    let state = tempfile::tempdir().unwrap();
    docker
        .model
        .lock()
        .unwrap()
        .fail
        .insert("GET /version".into(), 500);
    let cfg = DockerConfig {
        host: Some(format!("unix://{}", docker.socket().display())),
        prefix: Some("zuis-test-".into()),
        image: Some("zuis-test-user:1".into()),
        ..DockerConfig::default()
    };
    // The default wait: no `with_reprobe_after`.
    let rt = DockerRuntime::new(cfg, ME, state.path().to_owned(), FakeLink::new(&docker)).await;
    docker.add_image("zuis-test-user:1", "sha256:one", "1000:1000");
    docker.model.lock().unwrap().fail.clear();
    let asked = |d: &FakeDocker| {
        d.log()
            .iter()
            .filter(|r| r.path.ends_with("/version"))
            .count()
    };
    let before = asked(&docker);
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
    for _ in 0..3 {
        assert_eq!(rt.status(&r).await, RuntimeStatus::Unavailable);
    }
    assert_eq!(
        asked(&docker),
        before,
        "Docker was not asked within the ten seconds"
    );
    assert!(matches!(rt.availability(), Availability::Unavailable(_)));
}

#[tokio::test]
async fn a_refused_runner_is_named_in_the_start_error() {
    let w = world().await;
    let boxed = create(&w).await;
    *w.link.hello.lock().unwrap() = false;
    *w.link.refused.lock().unwrap() =
        Some("the runner speaks another protocol than the node's 1 (0.6.0)".into());
    let e = start(&w, &boxed).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::StartTimeout);
    assert!(e.message.contains("another protocol"), "{}", e.message);
    // With no refusal the text is the plain one.
    *w.link.refused.lock().unwrap() = None;
    let e = start(&w, &boxed).await.unwrap_err();
    assert!(e.message.ends_with(" s"), "{}", e.message);
}

const ZUIS_PASSWD: &str = "root:x:0:0::/root:/bin/sh\nzuis:x:1000:1000::/home/zuis:/bin/bash\n";

#[tokio::test]
async fn an_image_whose_user_is_a_name_gets_the_private_modes_and_its_uid_in_run_as() {
    let w = world_with_user("zuis", Some(ZUIS_PASSWD)).await;
    assert_eq!(
        w.rt.run_as().uid,
        Some(1000),
        "known from the files, before any start"
    );
    assert_eq!(w.rt.run_as().same_user, Some(true));
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    assert_eq!(token_mode(&w, &boxed), 0o600);
    let m = w.docker.model.lock().unwrap();
    // Only the bot's container is left: the one that read the files is gone.
    assert_eq!(m.containers.len(), 1);
    assert!(
        m.containers[0]
            .spec
            .to_string()
            .contains("uid=1000,gid=1000,mode=0700")
    );
}

#[tokio::test]
async fn a_name_that_cannot_be_resolved_keeps_the_open_modes_and_an_unknown_uid() {
    let w = world_with_user("zuis", None).await;
    assert_eq!(w.rt.run_as().uid, None);
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    assert_eq!(token_mode(&w, &boxed), 0o644);
}

#[tokio::test]
async fn an_image_built_again_with_another_user_is_read_again_at_the_next_start() {
    let w = world_with_user("zuis", Some(ZUIS_PASSWD)).await;
    let boxed = create(&w).await;
    start(&w, &boxed).await.unwrap();
    assert_eq!(token_mode(&w, &boxed), 0o600);
    // Built again under the same name: a user that is not zuisd's uid.
    w.docker.add_image("zuis-test-user:1", "sha256:two", "zuis");
    w.docker.add_image_file(
        "zuis-test-user:1",
        "/etc/passwd",
        "zuis:x:4000:4000::/home/zuis:/bin/bash\n",
    );
    w.docker
        .add_image_file("zuis-test-user:1", "/etc/group", "zuis:x:4000:\n");
    start(&w, &boxed).await.unwrap();
    assert_eq!(w.rt.run_as().uid, Some(4000));
    assert_eq!(w.rt.run_as().same_user, Some(false));
    assert_eq!(token_mode(&w, &boxed), 0o644);
}

// @proves container-host.non-root
#[tokio::test]
async fn an_image_whose_named_user_is_root_cannot_start() {
    let w = world_with_user("toor", Some("toor:x:0:0::/:/bin/sh\n")).await;
    // The probe already refused it.
    assert!(matches!(w.rt.availability(), Availability::Unavailable(why) if why.contains("root")));
}

// @ref SERVER-11, Auto trust: the runner writes it, in the volume.
#[tokio::test]
async fn the_runner_is_asked_to_record_the_trust_of_a_start_that_wants_it() {
    let w = world().await;
    let boxed = create(&w).await;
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
    for wanted in [None, Some("/home/zuis/.claude.json")] {
        let ctx = StartContext {
            trust: wanted.map(|path| TrustFile {
                path: path.into(),
                format: TrustFormat::Claude,
            }),
            ..ctx()
        };
        w.rt.start(&r, &ctx).await.unwrap();
        let sent = w.link.prepared.lock().unwrap().last().unwrap().clone();
        assert_eq!(
            sent.trust,
            wanted.map(|file| TrustReq {
                file: file.into(),
                format: TrustFileFormat::Claude,
            })
        );
    }
}
