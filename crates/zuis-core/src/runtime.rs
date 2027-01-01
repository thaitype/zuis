//! Where a bot runs (@ref CORE-11): the lifecycle of the place, and the terminal, the
//! files and the readers of the agent's files that go with it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;

use crate::error::CoreError;
use crate::files::BotFiles;
use crate::name::BotName;
use crate::terminal::{AgentKind, BotLabel, EngineError, EngineKind, SessionStore, TerminalEngine};

/// The name of a runtime, such as `local`: an open string, like a provider.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuntimeName(String);

impl RuntimeName {
    pub const LOCAL: &'static str = "local";

    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn local() -> Self {
        Self(Self::LOCAL.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for RuntimeName {
    fn default() -> Self {
        Self::local()
    }
}

impl std::fmt::Display for RuntimeName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a runtime says of the place a bot runs in. It only reads (@ref CORE-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeStatus {
    Running,
    Exited,
    Missing,
    /// Removed outside zuis, and which part is not there.
    Gone(Missing),
    Unavailable,
}

/// What a gone bot is missing (@ref CORE-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Volume,
    Container,
}

impl Missing {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Volume => "volume",
            Self::Container => "container",
        }
    }
}

/// What a remove leaves of the place a bot ran in: a volume, by its name, that is
/// kept for the user, or was already gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    pub name: String,
    pub kept: bool,
}

impl Leftover {
    /// The words for it. The only place they are made.
    pub fn text(&self) -> String {
        let name = &self.name;
        if self.kept {
            format!("the volume {name} was kept; remove it with `docker volume rm {name}`")
        } else {
            format!("the volume {name} was already gone")
        }
    }
}

/// What a remove answers when something was left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub detail: String,
    pub volume: Option<Leftover>,
}

impl From<Leftover> for Removal {
    fn from(left: Leftover) -> Self {
        Self {
            detail: left.text(),
            volume: Some(left),
        }
    }
}

/// Whether the agent's user is mapped away from the host's users (@ref CORE-12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserNamespace {
    None,
    UsernsRemap,
    Rootless,
}

/// Whether a runtime can be used now, and why not (`GET /v1/runtimes`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable(String),
}

/// Who the agent runs as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunAs {
    /// `None` while it is not known, such as an image whose user is a name.
    pub uid: Option<u32>,
    /// Whether it is the user of zuisd; `None` if that is not known.
    pub same_user: Option<bool>,
    pub user_namespace: UserNamespace,
}

/// A secret a runner proves itself with. It is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct RunnerToken(String);

impl RunnerToken {
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    /// For the one place that writes it where the runner reads it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for RunnerToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunnerToken(..)")
    }
}

/// Where the tokens of runners are made and kept (@ref RUNNER-1). Only a hash is
/// kept, so a token cannot be read back.
#[async_trait]
pub trait RunnerTokens: Send + Sync {
    /// A new token for the bot, which replaces the one it had: the old one is
    /// refused from then on.
    async fn issue(&self, bot: &BotName) -> Result<RunnerToken, CoreError>;
    /// The bot is removed: its token is void.
    async fn void(&self, bot: &BotName);
}

/// What a runtime says of itself: for a bot's view and for `GET /v1/runtimes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeFacts {
    pub name: RuntimeName,
    pub sandboxed: bool,
    pub run_as: RunAs,
    pub availability: Availability,
}

impl RuntimeFacts {
    /// For a bot whose runtime is not in the set: nothing is known of it.
    pub fn unknown(name: RuntimeName) -> Self {
        Self {
            name,
            sandboxed: false,
            run_as: RunAs {
                uid: None,
                same_user: None,
                user_namespace: UserNamespace::None,
            },
            availability: Availability::Unavailable("this runtime is not configured".into()),
        }
    }
}

/// What a start gives the runtime besides the bot.
#[derive(Debug, Clone, Default)]
pub struct StartContext {
    /// The profile of the bot, which picks the credentials a runtime hands in.
    pub profile: Option<crate::ProfileName>,
    /// New at each start, for a runtime with a runner.
    pub runner_token: Option<RunnerToken>,
    /// Whether the profile sets the agent's config folder itself (`CLAUDE_CONFIG_DIR`). If it
    /// does not, the agent keeps its own settings file in its home, beside the default folder.
    pub config_explicit: bool,
    /// Where to record the trust of the bot's home before the agent starts; none unless the
    /// user turned on auto trust (@ref SERVER-11).
    pub trust: Option<TrustFile>,
}

/// The agent's own file that says which folders are trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustFile {
    /// Where it is for the agent: in the runtime.
    pub path: PathBuf,
    pub format: TrustFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustFormat {
    /// `.claude.json` (@ref CLAUDE-4).
    Claude,
    /// `trusted_folders.toml` (@ref GROK-3).
    Grok,
}

/// What a runtime sets in the agent's environment, over what zuisd gives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentEnv {
    /// Variables with their value; they replace the same variable of the node's own.
    pub set: Vec<(String, String)>,
    /// Variables the shell fills from a file right before the agent starts (variable, path in
    /// the runtime): a credential is never in the line that is typed.
    pub from_files: Vec<(String, String)>,
}

/// What a runtime makes for a new bot.
#[derive(Debug, Clone)]
pub struct NewBot<'a> {
    pub bot: &'a BotName,
    /// Overrides the default place of the home.
    pub home: Option<PathBuf>,
    /// The bot's label in its terminal, which a runtime may put on what it makes.
    pub label: Option<&'a BotLabel>,
    pub instruction_file: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provisioned {
    pub home: PathBuf,
    /// The name of the box (container and volume) it made, if any.
    pub boxed: Option<String>,
}

/// One bot, as a runtime is asked about it.
#[derive(Debug, Clone, Copy)]
pub struct BotRef<'a> {
    pub bot: &'a BotName,
    pub label: &'a BotLabel,
    pub engine: EngineKind,
    pub home: &'a Path,
    pub config_dir: Option<&'a Path>,
    pub boxed: Option<&'a str>,
}

#[async_trait]
pub trait Runtime: Send + Sync {
    fn name(&self) -> RuntimeName;
    /// Fixed for the runtime.
    fn sandboxed(&self) -> bool;
    fn run_as(&self) -> RunAs;
    /// Whether the runtime can be used now. A runtime that cannot stays in the set: its
    /// status is `Unavailable`, and a start or a provision says why.
    fn availability(&self) -> Availability {
        Availability::Available
    }
    /// Whether the bot runs behind a runner, which proves itself with a token made at each
    /// start (@ref RUNNER-1).
    fn has_runner(&self) -> bool {
        false
    }
    /// What the runtime keeps after the bot is removed, by the name that
    /// `destroy` gives it in its note (a docker volume). `None` keeps nothing.
    fn kept_name(&self, _bot: &BotRef<'_>) -> Option<String> {
        None
    }
    /// What this runtime says of itself now.
    fn facts(&self) -> RuntimeFacts {
        RuntimeFacts {
            name: self.name(),
            sandboxed: self.sandboxed(),
            run_as: self.run_as(),
            availability: self.availability(),
        }
    }
    /// What a binding needs before the bot exists.
    fn engine_kind(&self) -> Option<EngineKind>;

    /// Makes what a new bot needs: its home first.
    async fn provision(&self, new: &NewBot<'_>) -> Result<Provisioned, CoreError>;
    /// Makes the place the agent runs in ready.
    async fn start(&self, bot: &BotRef<'_>, ctx: &StartContext) -> Result<(), CoreError>;
    /// After the agent was stopped as @ref CORE-6 says: the place it ran in.
    async fn stop(&self, bot: &BotRef<'_>) -> Result<(), CoreError>;
    /// Forgets the bot: what was made for it is let go, except its home. A note
    /// says what was left behind.
    async fn destroy(&self, bot: &BotRef<'_>) -> Result<Option<Leftover>, CoreError>;
    async fn status(&self, bot: &BotRef<'_>) -> RuntimeStatus;

    async fn engine(&self, bot: &BotRef<'_>) -> Result<Arc<dyn TerminalEngine>, EngineError>;
    async fn files(&self, bot: &BotRef<'_>) -> Result<Arc<dyn BotFiles>, EngineError>;
    /// The kind's reader of the bot's files, where they are.
    async fn sessions(
        &self,
        bot: &BotRef<'_>,
        kind: &Arc<dyn AgentKind>,
    ) -> Result<Option<Arc<dyn SessionStore>>, EngineError>;
    /// What this runtime puts in the agent's environment (the credential files a container
    /// holds). Asked right before the agent starts, after `start`'s check of the profile.
    fn agent_env(
        &self,
        _bot: &BotRef<'_>,
        _profile: &crate::ProfileName,
    ) -> Result<AgentEnv, CoreError> {
        Ok(AgentEnv::default())
    }
    /// The home of the user the agent runs as, in the runtime, when it is not zuisd's own: the
    /// place of the agent's default config folder (`~/.claude`). `None` means the home and the
    /// config variables of zuisd, which a bot on the same machine shares.
    fn agent_home(&self) -> Option<PathBuf> {
        None
    }
    /// Whether `command` can be run in the runtime: asked after `start`, before the agent is
    /// typed, so that a missing program is named and not left to a shell's "not found".
    async fn check_command(&self, _bot: &BotRef<'_>, _command: &str) -> Result<(), CoreError> {
        Ok(())
    }
    /// The folder of the bot's hook log, as a path in the runtime.
    fn hook_log_dir(&self, bot: &BotRef<'_>) -> PathBuf;
}

/// The runtimes of a node, by name.
#[derive(Default, Clone)]
pub struct RuntimeSet(Vec<Arc<dyn Runtime>>);

impl RuntimeSet {
    pub fn new(runtimes: Vec<Arc<dyn Runtime>>) -> Self {
        Self(runtimes)
    }

    pub fn get(&self, name: &RuntimeName) -> Option<&Arc<dyn Runtime>> {
        self.0.iter().find(|r| r.name() == *name)
    }

    /// What each runtime says of itself, in the order of the set.
    pub fn facts(&self) -> Vec<RuntimeFacts> {
        self.0.iter().map(|r| r.facts()).collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn Runtime>> {
        self.0.iter()
    }
}
