//! What the API says of where a bot runs (@ref CORE-6, @ref CORE-11, @ref CORE-12): the runtime of
//! a bot, the list of runtimes, and the codes of a runtime that is not there or cannot be used. The
//! `docker` runtime here is a stand-in that cannot be used and, when it can, keeps a volume.

#[path = "../../zuis-core/tests/support/mod.rs"]
mod support;

use std::sync::{Arc, Mutex};
use support::FakeEngine;

use async_trait::async_trait;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use zuis_api::{Client, ClientError, CreateBot};
use zuis_claude::ClaudeCode;
use zuis_core::terminal::{
    AgentKind, EngineError, EngineKind, Host, KindTable, SessionStore, TerminalAgent,
    TerminalEngine, builtin_profiles,
};
use zuis_core::{
    Availability, BotFiles, BotRef, Core, CoreError, ErrorCode, Leftover, Missing, NewBot,
    Provisioned, RunAs, Runtime, RuntimeName, RuntimeSet, RuntimeStatus, StartContext,
    UserNamespace,
};
use zuis_server::auth::Auth;
use zuis_server::home::HomeDirs;
use zuis_server::http::{App, HostRule, router};
use zuis_server::logs::Logs;
use zuis_server::registry::{ProfileBase, SqliteRegistry};

/// A runtime named `docker`: unavailable with a reason, or made available, and
/// then it keeps a volume that `destroy` names.
struct Boxed {
    unavailable: Mutex<Option<String>>,
    engine: Arc<FakeEngine>,
    /// Files are read as the local runtime reads them.
    local: Arc<zuis_server::local::LocalRuntime>,
    home: std::path::PathBuf,
    /// What a status says is missing, if anything.
    gone: Mutex<Option<Missing>>,
    /// The volume of a bot is not in Docker any more.
    volume_gone: Mutex<bool>,
}

#[async_trait]
impl Runtime for Boxed {
    fn name(&self) -> RuntimeName {
        RuntimeName::new("docker")
    }
    fn sandboxed(&self) -> bool {
        true
    }
    fn run_as(&self) -> RunAs {
        RunAs {
            uid: Some(1000),
            same_user: Some(false),
            user_namespace: UserNamespace::Rootless,
        }
    }
    fn availability(&self) -> Availability {
        match self.unavailable.lock().unwrap().clone() {
            Some(why) => Availability::Unavailable(why),
            None => Availability::Available,
        }
    }
    fn engine_kind(&self) -> Option<EngineKind> {
        Some(EngineKind("fake"))
    }
    async fn provision(&self, new: &NewBot<'_>) -> Result<Provisioned, CoreError> {
        if let Availability::Unavailable(why) = self.availability() {
            return Err(CoreError::new(ErrorCode::RuntimeUnavailable, why));
        }
        if new.home.is_some() {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                "a home cannot be given for a docker bot",
            ));
        }
        std::fs::create_dir_all(&self.home).unwrap();
        Ok(Provisioned {
            home: self.home.clone(),
            boxed: Some(format!("zuis-box-{}", new.bot)),
        })
    }
    async fn start(&self, _: &BotRef<'_>, _: &StartContext) -> Result<(), CoreError> {
        Err(CoreError::new(
            ErrorCode::RuntimeGone,
            "the container was removed outside zuis",
        ))
    }
    async fn stop(&self, _: &BotRef<'_>) -> Result<(), CoreError> {
        Ok(())
    }
    fn kept_name(&self, bot: &BotRef<'_>) -> Option<String> {
        bot.boxed.map(str::to_owned)
    }
    async fn destroy(&self, bot: &BotRef<'_>) -> Result<Option<Leftover>, CoreError> {
        Ok(Some(Leftover {
            name: bot.boxed.unwrap_or("?").to_owned(),
            kept: !*self.volume_gone.lock().unwrap(),
        }))
    }
    async fn status(&self, _: &BotRef<'_>) -> RuntimeStatus {
        match *self.gone.lock().unwrap() {
            Some(missing) => RuntimeStatus::Gone(missing),
            None => RuntimeStatus::Missing,
        }
    }
    async fn engine(&self, _: &BotRef<'_>) -> Result<Arc<dyn TerminalEngine>, EngineError> {
        Ok(self.engine.clone())
    }
    async fn files(&self, bot: &BotRef<'_>) -> Result<Arc<dyn BotFiles>, EngineError> {
        self.local.files(bot).await
    }
    async fn sessions(
        &self,
        _: &BotRef<'_>,
        _: &Arc<dyn AgentKind>,
    ) -> Result<Option<Arc<dyn SessionStore>>, EngineError> {
        Ok(None)
    }
    fn hook_log_dir(&self, _: &BotRef<'_>) -> std::path::PathBuf {
        "/nowhere".into()
    }
}

struct Server {
    _dir: tempfile::TempDir,
    url: String,
    client: Client,
    boxed: Arc<Boxed>,
}

async fn serve(with_docker: bool) -> Server {
    serve_with(with_docker, vec![]).await
}

async fn serve_with(with_docker: bool, extra: Vec<Arc<dyn Runtime>>) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let kinds = KindTable::new(vec![Arc::new(ClaudeCode::new())]);
    let base = ProfileBase {
        fixed: builtin_profiles(&kinds).unwrap(),
        kinds: kinds.clone(),
        user_home: dir.path().to_owned(),
    };
    let registry = Arc::new(
        SqliteRegistry::open(&dir.path().join("state"), &[EngineKind("fake")], base)
            .await
            .unwrap(),
    );
    let engine = Arc::new(FakeEngine::default());
    let local = Arc::new(zuis_server::local::LocalRuntime::new(
        vec![engine.clone()],
        Arc::new(HomeDirs::in_dir(dir.path().join("bots"))),
        dir.path().join("logs"),
    ));
    let boxed = Arc::new(Boxed {
        unavailable: Mutex::new(Some("ZUIS_DOCKER_IMAGE is not set".into())),
        engine: engine.clone(),
        local: local.clone(),
        home: dir.path().join("boxed-home"),
        gone: Mutex::new(None),
        volume_gone: Mutex::new(false),
    });
    let mut all: Vec<Arc<dyn Runtime>> = vec![local];
    if with_docker {
        all.push(boxed.clone());
    }
    all.extend(extra);
    let runtimes = Arc::new(RuntimeSet::new(all));
    let agent = TerminalAgent::new(runtimes.clone(), kinds).with_host(Host {
        user_home: dir.path().to_owned(),
        env: vec![],
    });
    let logs = Arc::new(Logs::new(registry.db(), 1 << 30));
    let core = Core::new(
        registry.clone(),
        runtimes,
        registry.clone(),
        vec![Arc::new(agent)],
    );
    let app = Arc::new(App::new(
        core,
        vec![],
        HostRule::any(),
        Auth::off(registry.db()),
        logs,
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let routes = router(app);
    tokio::spawn(async move { axum::serve(listener, routes).await });
    Server {
        _dir: dir,
        client: Client::new(&url).unwrap(),
        url,
        boxed,
    }
}

fn create(name: &str, runtime: Option<&str>, home: Option<&str>) -> CreateBot {
    CreateBot {
        name: name.into(),
        profile: "claude".into(),
        home: home.map(Into::into),
        runtime: runtime.map(Into::into),
    }
}

fn api_message<T: std::fmt::Debug>(result: Result<T, ClientError>) -> String {
    match result {
        Err(ClientError::Api { error, .. }) => error.message,
        other => panic!("{other:?}"),
    }
}

fn api_error<T: std::fmt::Debug>(result: Result<T, ClientError>) -> (u16, String) {
    match result {
        Err(ClientError::Api { status, error, .. }) => (status, error.code),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_bot_says_where_it_runs_and_who_as() {
    let s = serve(true).await;
    let made = s.client.create(&create("a", None, None)).await.unwrap();
    assert_eq!(made.runtime, "local");
    assert!(!made.sandboxed);
    assert_eq!(made.run_as.same_user, Some(true));
    assert_eq!(made.run_as.uid, Some(rustix::process::geteuid().as_raw()));
    assert_eq!(made.run_as.user_namespace, "none");
    // The same in the list and in a get.
    let got = s.client.bot("a").await.unwrap();
    assert_eq!((got.runtime.as_str(), got.sandboxed), ("local", false));
    let listed = s.client.bots(None, None, None).await.unwrap();
    assert_eq!(listed.items[0].runtime, "local");
    // A bot of a runtime that is not usable now is still shown with its facts.
    *s.boxed.unavailable.lock().unwrap() = None;
    let boxed = s
        .client
        .create(&create("b", Some("docker"), None))
        .await
        .unwrap();
    assert_eq!(boxed.runtime, "docker");
    assert!(boxed.sandboxed);
    assert_eq!(boxed.run_as.uid, Some(1000));
    assert_eq!(boxed.run_as.same_user, Some(false));
    assert_eq!(boxed.run_as.user_namespace, "rootless");
}

#[tokio::test]
async fn a_runtime_that_is_not_known_is_422_and_one_that_cannot_be_used_is_503() {
    let s = serve(true).await;
    assert_eq!(
        api_error(
            s.client
                .create(&create("a", Some("kubernetes"), None))
                .await
        ),
        (422, "runtime_unknown".into())
    );
    // The message names the runtimes of the node, as the node has them.
    assert_eq!(
        api_message(
            s.client
                .create(&create("a", Some("kubernetes"), None))
                .await
        ),
        "no runtime kubernetes; the runtimes are local, docker"
    );
    assert_eq!(
        api_error(s.client.create(&create("a", Some("docker"), None)).await),
        (503, "runtime_unavailable".into())
    );
    // Nothing was made by either.
    assert!(
        s.client
            .bots(None, None, None)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    // With no docker runtime at all, `docker` is as unknown as any name.
    let none = serve(false).await;
    assert_eq!(
        api_error(none.client.create(&create("a", Some("docker"), None)).await),
        (422, "runtime_unknown".into())
    );
    assert_eq!(
        api_message(none.client.create(&create("a", Some("docker"), None)).await),
        "no runtime docker; the runtimes are local"
    );
}

#[tokio::test]
async fn a_home_with_docker_is_an_invalid_request() {
    let s = serve(true).await;
    *s.boxed.unavailable.lock().unwrap() = None;
    assert_eq!(
        api_error(
            s.client
                .create(&create("a", Some("docker"), Some("/srv/x")))
                .await
        ),
        (400, "invalid_request".into())
    );
}

#[tokio::test]
async fn the_runtimes_are_listed_with_what_they_can_do_now() {
    let s = serve(true).await;
    let got = s.client.runtimes().await.unwrap();
    let names: Vec<_> = got.items.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["local", "docker"]);
    let (local, docker) = (&got.items[0], &got.items[1]);
    assert!(local.available && local.reason.is_none() && !local.sandboxed);
    assert!(!docker.available && docker.sandboxed);
    assert_eq!(
        docker.reason.as_deref(),
        Some("ZUIS_DOCKER_IMAGE is not set")
    );
    // Raw: `reason` is left out when there is none.
    let raw: Value = reqwest::get(format!("{}/v1/runtimes", s.url))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(raw["items"][0].get("reason").is_none());
    *s.boxed.unavailable.lock().unwrap() = None;
    assert!(s.client.runtimes().await.unwrap().items[1].available);
}

#[tokio::test]
async fn a_start_of_a_bot_whose_runtime_is_gone_is_409_runtime_gone() {
    let s = serve(true).await;
    *s.boxed.unavailable.lock().unwrap() = None;
    s.client
        .create(&create("b", Some("docker"), None))
        .await
        .unwrap();
    let started = s.client.start("b", &Default::default()).await;
    assert_eq!(api_error(started), (409, "runtime_gone".into()));
}

#[tokio::test]
async fn removing_a_bot_that_left_a_volume_says_so_and_a_plain_remove_is_204() {
    let s = serve(true).await;
    *s.boxed.unavailable.lock().unwrap() = None;
    s.client.create(&create("a", None, None)).await.unwrap();
    s.client
        .create(&create("b", Some("docker"), None))
        .await
        .unwrap();
    // The client: nothing left, then the volume named.
    assert!(s.client.remove("a", false).await.unwrap().is_none());
    let (left, _) = s.client.remove("b", true).await.unwrap().expect("a detail");
    let left = left.detail;
    assert!(
        left.contains("zuis-box-b") && left.contains("docker volume rm"),
        "{left}"
    );
    // On the wire: 204 with no body, and 200 with the detail.
    s.client.create(&create("c", None, None)).await.unwrap();
    let plain = reqwest::Client::new()
        .request(Method::DELETE, format!("{}/v1/bots/c", s.url))
        .send()
        .await
        .unwrap();
    assert_eq!(plain.status(), StatusCode::NO_CONTENT);
    s.client
        .create(&create("d", Some("docker"), None))
        .await
        .unwrap();
    let kept = reqwest::Client::new()
        .request(Method::DELETE, format!("{}/v1/bots/d?force=true", s.url))
        .send()
        .await
        .unwrap();
    assert_eq!(kept.status(), StatusCode::OK);
    let body: Value = kept.json().await.unwrap();
    assert!(body["detail"].as_str().unwrap().contains("zuis-box-d"));
    assert_eq!(body["volume"], json!({"name": "zuis-box-d", "kept": true}));
}

/// The real `docker` runtime, with the real hub for its link, and a node that
/// has no socket for runners: nothing is made, and the folder is named.
#[tokio::test]
async fn a_docker_bot_made_with_the_runner_socket_off_is_503_naming_the_folder() {
    let hub = zuis_server::runner::RunnerHub::new(zuis_server::runner::Timing::default());
    let why = "the state folder /srv/node/state is open to others and cannot be made private, \
               so no runner can connect";
    hub.set_off(why.into());
    let state = tempfile::tempdir().unwrap();
    let docker = zuis_docker::DockerRuntime::new(
        zuis_docker::DockerConfig {
            // No Docker is asked: this socket is not there.
            host: Some("unix:///nonexistent/docker.sock".into()),
            ..Default::default()
        },
        rustix::process::geteuid().as_raw(),
        state.path().to_owned(),
        hub,
    )
    .await;
    let s = serve_with(false, vec![Arc::new(docker)]).await;
    let got = s.client.runtimes().await.unwrap();
    let docker = got
        .items
        .iter()
        .find(|r| r.name == "docker")
        .expect("docker");
    assert!(!docker.available);
    assert_eq!(docker.reason.as_deref(), Some(why));
    let refused = s.client.create(&create("a", Some("docker"), None)).await;
    match refused {
        Err(ClientError::Api { status, error, .. }) => {
            assert_eq!((status, error.code.as_str()), (503, "runtime_unavailable"));
            assert!(
                error.message.contains("/srv/node/state"),
                "{}",
                error.message
            );
        }
        other => panic!("{other:?}"),
    }
    // A local bot is made as before.
    assert_eq!(
        s.client
            .create(&create("l", None, None))
            .await
            .unwrap()
            .runtime,
        "local"
    );
}

/// What a bot says it keeps after a remove is what the remove then names.
#[tokio::test]
async fn the_volume_of_a_bot_is_the_one_its_remove_names() {
    let s = serve(true).await;
    *s.boxed.unavailable.lock().unwrap() = None;
    for name in ["x", "y"] {
        let made = s
            .client
            .create(&create(name, Some("docker"), None))
            .await
            .unwrap();
        let expected = format!("zuis-box-{name}");
        assert_eq!(made.volume.as_deref(), Some(expected.as_str()));
        let got = s.client.bot(name).await.unwrap();
        assert_eq!(got.volume.as_deref(), Some(expected.as_str()));
        let listed = s.client.bots(None, None, None).await.unwrap();
        let listed = listed.items.iter().find(|b| b.name == name).unwrap();
        assert_eq!(listed.volume, got.volume);
        let detail = s
            .client
            .remove(name, true)
            .await
            .unwrap()
            .expect("a detail")
            .0
            .detail;
        let volume = got.volume.expect("volume");
        assert!(
            detail.contains(&format!("the volume {volume} was kept")),
            "{detail}"
        );
    }
    // Local keeps nothing: null on the wire, not left out.
    s.client.create(&create("l", None, None)).await.unwrap();
    let raw: Value = reqwest::get(format!("{}/v1/bots/l", s.url))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        raw["volume"].is_null() && raw.get("volume").is_some(),
        "{raw}"
    );
}

/// A remove says whether the volume was kept or was already gone, in words and
/// in a field the web page reads.
#[tokio::test]
async fn a_remove_says_whether_the_volume_was_kept_or_already_gone() {
    let s = serve(true).await;
    *s.boxed.unavailable.lock().unwrap() = None;
    let http = reqwest::Client::new();
    let remove = |name: &'static str| {
        let url = format!("{}/v1/bots/{name}?force=true", s.url);
        let http = http.clone();
        async move { http.delete(url).send().await.unwrap() }
    };
    s.client
        .create(&create("k", Some("docker"), None))
        .await
        .unwrap();
    let kept = remove("k").await;
    assert_eq!(kept.status(), StatusCode::OK);
    assert_eq!(
        kept.json::<Value>().await.unwrap(),
        json!({
            "detail": "the volume zuis-box-k was kept; remove it with `docker volume rm zuis-box-k`",
            "volume": {"name": "zuis-box-k", "kept": true}
        })
    );
    s.client
        .create(&create("g", Some("docker"), None))
        .await
        .unwrap();
    *s.boxed.volume_gone.lock().unwrap() = true;
    let gone = remove("g").await;
    assert_eq!(gone.status(), StatusCode::OK);
    assert_eq!(
        gone.json::<Value>().await.unwrap(),
        json!({
            "detail": "the volume zuis-box-g was already gone",
            "volume": {"name": "zuis-box-g", "kept": false}
        })
    );
    // The client gives the text, which is what `zuis rm` prints.
    *s.boxed.volume_gone.lock().unwrap() = false;
    s.client
        .create(&create("c", Some("docker"), None))
        .await
        .unwrap();
    let text = s.client.remove("c", true).await.unwrap();
    assert_eq!(
        text.as_ref().map(|(removed, _)| removed.detail.as_str()),
        Some("the volume zuis-box-c was kept; remove it with `docker volume rm zuis-box-c`")
    );
    // A local bot keeps nothing: 204 as before.
    s.client.create(&create("l", None, None)).await.unwrap();
    assert_eq!(remove("l").await.status(), StatusCode::NO_CONTENT);
}

/// A gone bot says what is missing; any other bot says null.
#[tokio::test]
async fn a_gone_bot_names_what_is_missing() {
    let s = serve(true).await;
    *s.boxed.unavailable.lock().unwrap() = None;
    s.client
        .create(&create("b", Some("docker"), None))
        .await
        .unwrap();
    s.client.create(&create("l", None, None)).await.unwrap();
    let raw = |name: &'static str| {
        let url = format!("{}/v1/bots/{name}", s.url);
        async move {
            reqwest::get(url)
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()
        }
    };
    // Not gone: null, and the key is there.
    let fine = raw("b").await;
    assert_eq!(fine["reason"], "created");
    assert!(fine["missing"].is_null() && fine.as_object().unwrap().contains_key("missing"));
    *s.boxed.gone.lock().unwrap() = Some(Missing::Volume);
    let bot = raw("b").await;
    assert_eq!(
        (bot["reason"].as_str(), bot["missing"].as_str()),
        (Some("gone"), Some("volume"))
    );
    *s.boxed.gone.lock().unwrap() = Some(Missing::Container);
    let bot = raw("b").await;
    assert_eq!(
        (bot["reason"].as_str(), bot["missing"].as_str()),
        (Some("gone"), Some("container"))
    );
    // In the list too, and a local bot is null whatever the docker one is.
    let listed = s.client.bots(None, None, None).await.unwrap();
    let find = |name: &str| {
        listed
            .items
            .iter()
            .find(|b| b.name == name)
            .unwrap()
            .missing
            .clone()
    };
    assert_eq!(find("b").as_deref(), Some("container"));
    assert_eq!(find("l"), None);
}

/// The start line is made in one place, for every runtime.
#[tokio::test]
async fn the_start_line_of_a_runtime_that_cannot_be_used_says_why() {
    let s = serve(true).await;
    let facts = s.boxed.facts();
    assert_eq!(
        zuis_server::daemon::runtime_line(&facts),
        "runtime docker: unavailable (ZUIS_DOCKER_IMAGE is not set), sandboxed, bots run as uid 1000, user namespace rootless, same user as zuisd: no"
    );
    *s.boxed.unavailable.lock().unwrap() = None;
    assert!(
        zuis_server::daemon::runtime_line(&s.boxed.facts())
            .starts_with("runtime docker: available, sandboxed")
    );
}
