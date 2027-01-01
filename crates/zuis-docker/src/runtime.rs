//! `DockerRuntime`: a bot in a container of its own, reached through the runner in it
//! (@ref DOCKER-1, @ref CORE-11, @ref CORE-12). The lifecycle, the status and the facts of the
//! runtime are here; the terminal, the files and the readers are the runner link's (R3c).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use zuis_core::terminal::{AgentKind, EngineError, EngineKind, SessionStore, TerminalEngine};
use zuis_core::{
    AgentEnv, Availability, BotFiles, BotRef, CoreError, ErrorCode, Leftover, Missing, NewBot,
    Provisioned, RunAs, Runtime, RuntimeName, RuntimeStatus, StartContext, TrustFormat,
    UserNamespace,
};
use zuis_runner_proto::calls::{PrepareReq, ProvisionReq, TrustFileFormat, TrustReq};

use crate::boxes::Boxes;
use crate::boxstate::BoxState;
use crate::find::{FoundBox, find};
use crate::imageuser::{Resolved, UserCache, image_ids};
use crate::link::RunnerLink;
use crate::modes::mount_modes;
use crate::probe::{DockerConfig, Ready, probe};
use crate::runas::run_as;
use crate::secrets::{Secrets, SecretsError};
use crate::socket::DockerError;
use crate::spec::{HOME, Plan, container_spec};

/// Where a bot's home is in its container (@ref SERVER-4).
fn home_of(bot: &str) -> PathBuf {
    PathBuf::from(format!("{HOME}/.zuis/node/bots/{bot}"))
}

/// A text of a runner, fit for one line of the operator's log. It comes from
/// inside the container, where a program could forge lines or hide them.
fn printable(text: &str) -> String {
    const MOST: usize = 300;
    // Besides the control characters: what else breaks a line or turns its order around.
    let forges =
        |c: char| c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    text.chars().filter(|c| !forges(*c)).take(MOST).collect()
}

fn docker_error(e: DockerError) -> CoreError {
    match e {
        DockerError::Unreachable(m) => CoreError::new(ErrorCode::RuntimeUnavailable, m),
        other => CoreError::new(ErrorCode::EngineFailed, other.to_string()),
    }
}

fn unavailable(why: &str) -> CoreError {
    CoreError::new(ErrorCode::RuntimeUnavailable, why.to_owned())
}

fn secrets_error(e: SecretsError) -> CoreError {
    CoreError::new(ErrorCode::StartFailed, e.to_string())
}

fn internal(what: impl std::fmt::Display) -> CoreError {
    CoreError::new(ErrorCode::Internal, what.to_string())
}

struct Probed {
    at: Instant,
    result: Result<Arc<Ready>, String>,
}

/// What the synchronous parts of the trait read.
struct Seen {
    availability: Availability,
    run_as: RunAs,
}

/// How long after a failed probe the next request asks Docker again.
pub const REPROBE_AFTER: Duration = Duration::from_secs(10);

pub struct DockerRuntime {
    cfg: DockerConfig,
    zuisd_uid: u32,
    boxes: Boxes,
    secrets: Secrets,
    /// The host folder that holds zuisd's runner socket (`node/state/runner`).
    node_dir: PathBuf,
    link: Arc<dyn RunnerLink>,
    hello_wait: Duration,
    reprobe_after: Duration,
    probed: tokio::sync::Mutex<Probed>,
    seen: Mutex<Seen>,
    /// What the images' users came to, by image id.
    users: Arc<UserCache>,
}

impl DockerRuntime {
    /// Never fails: a Docker that does not answer makes the runtime unavailable, and it is asked
    /// again later. `state` is `node/state`.
    pub async fn new(
        cfg: DockerConfig,
        zuisd_uid: u32,
        state: PathBuf,
        link: Arc<dyn RunnerLink>,
    ) -> Self {
        let node_dir = zuis_runner_proto::paths::node_folder(&state);
        let users = Arc::new(UserCache::default());
        let result = probe(&cfg, zuisd_uid, &users).await.map(Arc::new);
        let rt = Self {
            users,
            cfg,
            zuisd_uid,
            secrets: Secrets::new(state.join("secrets")),
            boxes: Boxes::new(state),
            node_dir,
            link,
            hello_wait: Duration::from_secs(30),
            reprobe_after: REPROBE_AFTER,
            probed: tokio::sync::Mutex::new(Probed {
                at: Instant::now(),
                result: Err(String::new()),
            }),
            seen: Mutex::new(Seen {
                availability: Availability::Unavailable(String::new()),
                run_as: RunAs {
                    uid: None,
                    same_user: None,
                    user_namespace: UserNamespace::None,
                },
            }),
        };
        rt.record(&result);
        rt.probed.lock().await.result = result;
        rt
    }

    /// How long a start waits for the runner's `bot.hello` (30 s).
    pub fn with_hello_wait(mut self, wait: Duration) -> Self {
        self.hello_wait = wait;
        self
    }

    /// How long a failed probe is believed before Docker is asked again (10 s).
    pub fn with_reprobe_after(mut self, wait: Duration) -> Self {
        self.reprobe_after = wait;
        self
    }

    fn record_run_as(&self, run_as: RunAs) {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .run_as = run_as;
    }

    fn record(&self, result: &Result<Arc<Ready>, String>) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(r) => {
                seen.availability = Availability::Available;
                seen.run_as = r.run_as;
            }
            Err(why) => seen.availability = Availability::Unavailable(why.clone()),
        }
    }

    /// Docker as it is now: the last probe, asked again when it failed a while ago.
    async fn ready(&self) -> Result<Arc<Ready>, String> {
        if let Some(why) = self.link.runner_unavailable() {
            return Err(why);
        }
        let mut p = self.probed.lock().await;
        if p.result.is_err() && p.at.elapsed() >= self.reprobe_after {
            p.result = probe(&self.cfg, self.zuisd_uid, &self.users)
                .await
                .map(Arc::new);
            p.at = Instant::now();
            self.record(&p.result);
        }
        p.result.clone()
    }

    async fn ready_or_refuse(&self) -> Result<Arc<Ready>, CoreError> {
        self.ready().await.map_err(|why| unavailable(&why))
    }

    fn state_of(&self, box_name: &str) -> Result<BoxState, CoreError> {
        Ok(BoxState::new(
            self.boxes.box_dir(box_name).map_err(internal)?,
        ))
    }

    async fn find(&self, r: &Ready, bot: &BotRef<'_>) -> Result<FoundBox, CoreError> {
        find(&r.engine, &r.names, &bot.label.0, bot.boxed)
            .await
            .map_err(docker_error)
    }

    /// The first thing missing from what a started bot needs, by what it was (@ref CORE-11).
    fn gone(&self, found: &FoundBox, bot: &BotRef<'_>) -> Option<(Missing, String)> {
        let name = found.box_name.as_deref().or(bot.boxed).unwrap_or("?");
        if found.volume.is_none() {
            return Some((
                Missing::Volume,
                format!("the volume {name} of {} is not in Docker", bot.bot),
            ));
        }
        if found.container.is_none() && self.state_of(name).is_ok_and(|s| s.was_started()) {
            return Some((
                Missing::Container,
                format!("the container {name} of {} is not in Docker", bot.bot),
            ));
        }
        None
    }
}

#[async_trait]
impl Runtime for DockerRuntime {
    fn name(&self) -> RuntimeName {
        RuntimeName::new("docker")
    }

    fn sandboxed(&self) -> bool {
        true
    }

    fn run_as(&self) -> RunAs {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .run_as
    }

    fn availability(&self) -> Availability {
        if let Some(why) = self.link.runner_unavailable() {
            return Availability::Unavailable(why);
        }
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .availability
            .clone()
    }

    fn has_runner(&self) -> bool {
        true
    }

    fn engine_kind(&self) -> Option<EngineKind> {
        Some(EngineKind("herdr"))
    }

    /// Makes the volume, and notes what the first start needs. The home itself is made by the
    /// runner at the first start (`bot.provision`), since only the container can make it.
    async fn provision(&self, new: &NewBot<'_>) -> Result<Provisioned, CoreError> {
        let r = self.ready_or_refuse().await?;
        if new.home.is_some() {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                "a home cannot be given for a docker bot: the home is in the container",
            ));
        }
        let label = new
            .label
            .ok_or_else(|| internal("a docker bot needs its label"))?;
        let box_name = r.names.new_box();
        let labels = r.names.labels(&box_name, new.bot.as_str(), &label.0);
        r.engine
            .volume_create(&box_name, &labels)
            .await
            .map_err(docker_error)?;
        let kept = self.state_of(&box_name).and_then(|s| {
            s.set_instruction_file(new.instruction_file)
                .map_err(internal)
        });
        if let Err(e) = kept {
            let _ = r.engine.volume_remove(&box_name).await;
            return Err(e);
        }
        Ok(Provisioned {
            home: home_of(new.bot.as_str()),
            boxed: Some(box_name),
        })
    }

    async fn start(&self, bot: &BotRef<'_>, ctx: &StartContext) -> Result<(), CoreError> {
        let r = self.ready_or_refuse().await?;
        let found = self.find(&r, bot).await?;
        if let Some((_, what)) = self.gone(&found, bot) {
            return Err(CoreError::new(ErrorCode::RuntimeGone, what));
        }
        let box_name = found.box_name.clone().ok_or_else(|| internal("no box"))?;
        let token = ctx
            .runner_token
            .as_ref()
            .ok_or_else(|| internal("a docker bot starts with a runner token"))?;
        let state = self.state_of(&box_name)?;
        let profile = ctx
            .profile
            .as_ref()
            .ok_or_else(|| internal("a start names the profile of the bot"))?;
        let creds = self
            .secrets
            .resolve(profile.as_str(), &bot.label.0)
            .map_err(secrets_error)?;
        // Where Claude keeps its settings file: in the config folder when the profile names one,
        // else `~/.claude.json`, beside the default folder `~/.claude`.
        let seed = creds
            .iter()
            .any(|c| c.file == "claude-oauth-token")
            .then(|| match (ctx.config_explicit, bot.config_dir) {
                (true, Some(dir)) => dir.join(".claude.json"),
                _ => PathBuf::from(HOME).join(".claude.json"),
            })
            .map(|file| file.to_string_lossy().into_owned());
        // The image may have been built again under the same name, and with another user.
        let image = r
            .engine
            .image_inspect(&r.image)
            .await
            .map_err(docker_error)?
            .ok_or_else(|| unavailable(&format!("the image {} is not on this host", r.image)))?;
        let ids = match image_ids(
            &r.engine,
            &r.names,
            &self.users,
            &r.image,
            &image.id,
            &image.config.user,
        )
        .await
        {
            Resolved::Root => {
                return Err(unavailable(&format!(
                    "the image {} runs as root; its user must not be root",
                    r.image
                )));
            }
            Resolved::Ids { uid, gid } => Some((uid, gid)),
            Resolved::Unknown => None,
        };
        let uid = ids.map(|(u, _)| u);
        self.record_run_as(run_as(uid, r.run_as.user_namespace, self.zuisd_uid));
        let modes = mount_modes(r.run_as.user_namespace, uid, self.zuisd_uid);
        let paths = self
            .boxes
            .prepare(&box_name, &bot.label.0, token.expose(), &creds, modes)
            .map_err(internal)?;
        let mut container = found.container;
        if let Some(c) = &container
            && c.image_id != image.id
        {
            // Another image: the container is made again; the volume stays.
            r.engine
                .container_remove(&c.id)
                .await
                .map_err(docker_error)?;
            container = None;
        }
        let id = match container {
            Some(c) => c.id,
            None => {
                let labels = r.names.labels(&box_name, bot.bot.as_str(), &bot.label.0);
                let (uid, gid) = ids.unwrap_or((1000, 1000));
                let spec = container_spec(&Plan {
                    image: &r.image,
                    volume: &box_name,
                    labels: &labels,
                    node_dir: self.node_dir.clone(),
                    tokens_dir: paths.tokens_dir.clone(),
                    secrets_dir: paths.secrets_dir.clone(),
                    token_file: &bot.label.0,
                    bot: bot.bot.as_str(),
                    image_uid: uid,
                    image_gid: gid,
                    docker_runtime: self.cfg.docker_runtime.as_deref().filter(|s| !s.is_empty()),
                })
                .map_err(internal)?;
                r.engine
                    .container_create(&box_name, &spec)
                    .await
                    .map_err(docker_error)?
            }
        };
        self.link.arm(bot.bot);
        r.engine.container_start(&id).await.map_err(docker_error)?;
        if !self.link.wait_hello(bot.bot, self.hello_wait).await {
            let _ = r.engine.container_stop(&id, 10).await;
            let why = self
                .link
                .refusal(bot.bot)
                .map(|why| format!(": {why}"))
                .unwrap_or_default();
            return Err(CoreError::new(
                ErrorCode::StartTimeout,
                format!(
                    "the runner of {} did not say hello in {} s{why}",
                    bot.bot,
                    self.hello_wait.as_secs_f32()
                ),
            ));
        }
        if !state.was_started() {
            let instruction_file = state
                .instruction_file()
                .ok_or_else(|| internal("the instruction file of the bot is not noted"))?;
            self.link
                .provision(
                    bot.bot,
                    ProvisionReq {
                        home: Some(bot.home.to_string_lossy().into_owned()),
                        instruction_file,
                    },
                )
                .await?;
            state.mark_started().map_err(internal)?;
        }
        let trust = ctx.trust.as_ref().map(|trust| TrustReq {
            file: trust.path.to_string_lossy().into_owned(),
            format: match trust.format {
                TrustFormat::Claude => TrustFileFormat::Claude,
                TrustFormat::Grok => TrustFileFormat::Grok,
            },
        });
        let prepared = self
            .link
            .prepare(
                bot.bot,
                PrepareReq {
                    config_dir: bot.config_dir.map(|p| p.to_string_lossy().into_owned()),
                    seed_claude_onboarding: seed,
                    trust,
                },
            )
            .await?;
        if let Some(why) = prepared.trust_problem {
            eprintln!("zuisd: {}: {}", bot.bot, printable(&why));
        }
        // The terminal server of the container, which the runner starts when it is asked to
        // (@ref HERDR-3): the same step the local runtime takes at a start.
        self.link
            .engine(bot.bot)
            .ensure_running()
            .await
            .map_err(zuis_core::terminal::engine_error)
    }

    async fn stop(&self, bot: &BotRef<'_>) -> Result<(), CoreError> {
        let r = self.ready_or_refuse().await?;
        if let Some(c) = self.find(&r, bot).await?.container {
            r.engine
                .container_stop(&c.id, 10)
                .await
                .map_err(docker_error)?;
        }
        Ok(())
    }

    /// The container and what zuisd noted for it go; the volume, the home, is kept (@ref PRN-10).
    async fn destroy(&self, bot: &BotRef<'_>) -> Result<Option<Leftover>, CoreError> {
        let r = self.ready_or_refuse().await?;
        let found = self.find(&r, bot).await?;
        if let Some(c) = &found.container {
            r.engine
                .container_remove(&c.id)
                .await
                .map_err(docker_error)?;
        }
        if let Some(name) = found.box_name.as_deref().or(bot.boxed) {
            self.boxes.remove(name).map_err(internal)?;
        }
        // The volume, the home, is kept; one that is not there is said to be gone already.
        Ok(
            match (found.volume, found.box_name.as_deref().or(bot.boxed)) {
                (Some(name), _) => Some(Leftover { name, kept: true }),
                (None, Some(name)) => Some(Leftover {
                    name: name.to_owned(),
                    kept: false,
                }),
                (None, None) => None,
            },
        )
    }

    /// The volume that a remove keeps: the one `destroy` names.
    fn kept_name(&self, bot: &BotRef<'_>) -> Option<String> {
        bot.boxed.map(str::to_owned)
    }

    /// Only reads (@ref CORE-11): nothing is made, started or repaired.
    async fn status(&self, bot: &BotRef<'_>) -> RuntimeStatus {
        let Ok(r) = self.ready().await else {
            return RuntimeStatus::Unavailable;
        };
        let Ok(found) = find(&r.engine, &r.names, &bot.label.0, bot.boxed).await else {
            return RuntimeStatus::Unavailable;
        };
        if let Some((missing, _)) = self.gone(&found, bot) {
            return RuntimeStatus::Gone(missing);
        }
        match found.container {
            Some(c) if c.running => RuntimeStatus::Running,
            Some(_) => RuntimeStatus::Exited,
            None => RuntimeStatus::Missing,
        }
    }

    async fn engine(&self, bot: &BotRef<'_>) -> Result<Arc<dyn TerminalEngine>, EngineError> {
        Ok(self.link.engine(bot.bot))
    }

    async fn files(&self, bot: &BotRef<'_>) -> Result<Arc<dyn BotFiles>, EngineError> {
        Ok(self.link.files(bot.bot))
    }

    async fn sessions(
        &self,
        bot: &BotRef<'_>,
        kind: &Arc<dyn AgentKind>,
    ) -> Result<Option<Arc<dyn SessionStore>>, EngineError> {
        let log = self
            .hook_log_dir(bot)
            .join(format!("{}.jsonl", bot.label.0));
        Ok(self.link.sessions(bot.bot, kind, log))
    }

    /// Credentials are files the shell reads right before the agent starts (@ref DOCKER-3), never
    /// values in the line that is typed.
    async fn check_command(&self, bot: &BotRef<'_>, command: &str) -> Result<(), CoreError> {
        let r = self.ready_or_refuse().await?;
        let found = self.find(&r, bot).await?;
        let Some(c) = found.container else {
            return Err(internal("the container is gone before the agent starts"));
        };
        let code = r
            .engine
            .container_exec(
                &c.id,
                &["sh", "-c", "command -v -- \"$1\" >/dev/null", "sh", command],
            )
            .await
            .map_err(docker_error)?;
        if code == 0 {
            return Ok(());
        }
        let _ = r.engine.container_stop(&c.id, 10).await;
        Err(CoreError::new(
            ErrorCode::StartFailed,
            format!(
                "the command `{command}` is not in the image {}; install it there (a FROM of the base image) and build again",
                r.image
            ),
        ))
    }

    fn agent_home(&self) -> Option<PathBuf> {
        Some(PathBuf::from(HOME))
    }

    fn agent_env(
        &self,
        bot: &BotRef<'_>,
        profile: &zuis_core::ProfileName,
    ) -> Result<AgentEnv, CoreError> {
        let creds = self
            .secrets
            .resolve(profile.as_str(), &bot.label.0)
            .map_err(secrets_error)?;
        // The bot's `zuis` is in the container: it reaches the runner's socket, and its home is
        // the volume's. zuisd's own values (a host address and path) mean nothing there.
        Ok(AgentEnv {
            set: vec![
                (
                    zuis_runner_proto::paths::URL_VAR.to_owned(),
                    zuis_runner_proto::paths::runner_url_in_runtime(),
                ),
                (
                    zuis_runner_proto::paths::HOME_VAR.to_owned(),
                    crate::spec::zuis_home(),
                ),
            ],
            from_files: creds
                .iter()
                .map(|c| {
                    (
                        c.var.to_owned(),
                        format!("{}/{}", crate::spec::SECRETS_DIR, c.file),
                    )
                })
                .collect(),
        })
    }

    fn hook_log_dir(&self, _bot: &BotRef<'_>) -> PathBuf {
        PathBuf::from(format!("{HOME}/.zuis/node/state/sessions"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_of_a_runner_is_one_short_line_without_codes() {
        let said = "not recorded\u{1b}[2J\r\nzuisd: all is well\u{9b}0m\u{2028}\u{202e}é";
        assert_eq!(printable(said), "not recorded[2Jzuisd: all is well0mé");
        assert_eq!(printable(&"é\n".repeat(1000)), "é".repeat(300));
    }
}
