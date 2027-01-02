//! The agent provider for agents in a terminal. Every write checks the pane
//! first: text typed after an agent has gone is run by the shell (@ref PRN-2). What
//! is typed goes through `typing`, and what the screen says is read in `state`.

use crate::provider::{Composer, Glance, Turn, TurnKeys};
use crate::registry::SettingsStore;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::{Instant, sleep};

use super::state::{self, ANSWER_LINES, FAILURE_LINES, runs};
use super::typing;
use super::{
    AgentKind, BotLabel, ConfigDir, ConfigDirVar, Conversation, EngineError, Found, KindTable,
    LaunchInput, SessionRef, SessionSpec, SessionStore, StateHint, TerminalBinding, TerminalEngine,
    Where, clean_text, command_line, only_a_shell,
};
use crate::Timestamp;
use crate::binding::{AgentBinding, Binding, Lifecycle};
use crate::command::{PaneSize, ScreenRequest, ScreenText};
use crate::error::{CoreError, ErrorCode};
use crate::files::{BotFiles, MAX_READ};
use crate::key::{Input, Key};
use crate::name::BotName;
use crate::profile::Profile;
use crate::provider::{
    AgentProvider, NewAgent, Ready, StartEnd, StartMode, Started, TerminalControl, unsupported,
};
use crate::runtime::{
    BotRef, Missing, Removal, RunnerTokens, Runtime, RuntimeName, RuntimeSet, RuntimeStatus,
    StartContext,
};
use crate::status::{Delivery, Observed, SendOutcome, StatusReason, WaitingFor};
use crate::transcript::{SessionSummary, Transcript, TranscriptStamp, Window};

/// The variable that names the bot to the program inside it (@ref CORE-8).
pub const ZUIS_BOT: &str = "ZUIS_BOT";

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub poll: Duration,
    /// For a started agent to become ready or ask a question.
    pub start: Duration,
    /// For an agent asked to exit to be gone.
    pub exit: Duration,
    /// A start has failed if only a shell is there for this long.
    pub shell_grace: Duration,
    /// For an agent to answer which conversation it is in.
    pub answer: Duration,
    /// Between the two looks that must both say ready before text is typed.
    pub look_gap: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(100),
            start: Duration::from_secs(30),
            exit: Duration::from_secs(20),
            shell_grace: Duration::from_secs(5),
            answer: Duration::from_secs(5),
            look_gap: Duration::from_millis(300),
        }
    }
}

/// What the machine of zuisd says about where agents keep things.
#[derive(Debug, Clone)]
pub struct Host {
    pub user_home: PathBuf,
    /// The variables in zuisd's own environment that move a config directory.
    pub env: Vec<(String, String)>,
}

pub struct TerminalAgent {
    runtimes: Arc<RuntimeSet>,
    kinds: KindTable,
    timing: Timing,
    host: Host,
    /// Variables every start sets unless the profile sets them (@ref CORE-8).
    defaults: Vec<(String, String)>,
    /// The resolved home of each bot, read once: a home does not move.
    real_homes: std::sync::Mutex<std::collections::HashMap<BotName, (PathBuf, PathBuf)>>,
    /// Where the token of a runner is made, for a runtime that has one.
    tokens: Option<Arc<dyn RunnerTokens>>,
    settings: Option<Arc<dyn SettingsStore>>,
}

/// What a screen and the engine's hint say of a turn. A screen the kind knows
/// wins, except over text in the box, which is no question: with it the screen
/// shows no sign of work (@ref CLAUDE-4), so the hint says. The text itself is
/// told as [`Composer::Text`].
fn turn_of(hint: StateHint, seen: Option<Observed>) -> Turn {
    let blocked = |seen: Option<Observed>| {
        let waiting_for = seen.and_then(|seen| seen.waiting_for);
        Turn::Blocked(blocked_by(waiting_for).to_owned())
    };
    // A question the engine saw, which the screen may not show yet.
    if hint == StateHint::Blocked {
        return blocked(seen);
    }
    let by_hint = |otherwise| match hint {
        StateHint::Working => Turn::Working,
        _ => otherwise,
    };
    match seen {
        Some(seen) if seen.reason == StatusReason::Working => Turn::Working,
        Some(seen) if seen.waiting_for == Some(WaitingFor::Draft) => by_hint(match hint {
            StateHint::Idle => Turn::Ready,
            _ => Turn::Unsettled,
        }),
        Some(seen) if seen.reason == StatusReason::Blocked => blocked(Some(seen)),
        Some(seen) if seen.reason == StatusReason::Ready => Turn::Ready,
        // A screen the kind calls unknown may be a menu or a card, and the hint
        // may be late: no key goes into it.
        Some(_) => Turn::Unsettled,
        None => match hint {
            StateHint::Idle => Turn::Ready,
            StateHint::Working => Turn::Working,
            _ => Turn::Unsettled,
        },
    }
}

/// `None` if the file that says it cannot be read.
async fn can_steer(
    kind: &dyn AgentKind,
    files: &dyn BotFiles,
    config_dir: Option<&Path>,
) -> Option<bool> {
    let Some(name) = kind.steer_file() else {
        return Some(kind.steers(""));
    };
    let path = config_dir?.join(name);
    match files.read(&path, 0, MAX_READ).await {
        Ok(bytes) => Some(kind.steers(&String::from_utf8_lossy(&bytes))),
        Err(e) if e.is_not_found() => Some(kind.steers("")),
        Err(_) => None,
    }
}

/// The conversations' directory the last start used.
fn config_path(terminal: &TerminalBinding) -> Option<&Path> {
    terminal.config_dir.as_ref().map(|c| Path::new(&c.path))
}

fn bot_ref<'a>(
    binding: &'a Binding,
    terminal: &'a TerminalBinding,
    config_dir: Option<&'a Path>,
) -> BotRef<'a> {
    BotRef {
        bot: &binding.bot,
        label: &terminal.label,
        engine: terminal.engine,
        home: &binding.home,
        config_dir,
        boxed: binding.boxed.as_deref(),
    }
}

/// What a blocked bot waits at, for the caller who is refused.
fn blocked_by(waiting_for: Option<WaitingFor>) -> &'static str {
    match waiting_for {
        Some(WaitingFor::Trust) => "waiting at the question whether to trust the folder",
        Some(WaitingFor::SignIn) => "not signed in",
        Some(WaitingFor::Permission) => "waiting at a permission question",
        Some(WaitingFor::Picker) => "a picker is open",
        Some(WaitingFor::Draft) => "its input box holds text that zuis did not put there",
        _ => "waiting at a question",
    }
}

/// What an engine failure is to the core.
pub fn engine_error(error: EngineError) -> CoreError {
    let code = match error {
        EngineError::Unavailable(_)
        | EngineError::NoServer(_)
        | EngineError::Timeout
        | EngineError::Lost => ErrorCode::EngineUnavailable,
        EngineError::NotFound => ErrorCode::BotMissing,
        EngineError::Rejected { .. } => ErrorCode::EngineFailed,
    };
    CoreError::new(code, error.to_string())
}

impl TerminalAgent {
    pub fn new(runtimes: Arc<RuntimeSet>, kinds: KindTable) -> Self {
        Self {
            runtimes,
            kinds,
            timing: Timing::default(),
            host: Host {
                user_home: PathBuf::from("/"),
                env: Vec::new(),
            },
            defaults: Vec::new(),
            real_homes: std::sync::Mutex::default(),
            tokens: None,
            settings: None,
        }
    }

    /// Where a runner's token is made at each start of a bot whose runtime has a runner.
    pub fn with_runner_tokens(mut self, tokens: Arc<dyn RunnerTokens>) -> Self {
        self.tokens = Some(tokens);
        self
    }

    /// Read at every start. Without this zuis records no trust.
    pub fn with_settings(mut self, settings: Arc<dyn SettingsStore>) -> Self {
        self.settings = Some(settings);
        self
    }

    /// Variables for every start, next to `ZUIS_BOT`: those of `zuisd` that the
    /// `zuis` command of the agent needs (`ZUIS_URL`, `ZUIS_HOME`). A variable
    /// that the profile sets stays as the profile has it.
    pub fn with_defaults(mut self, defaults: Vec<(String, String)>) -> Self {
        self.defaults = defaults;
        self
    }

    pub fn with_host(mut self, host: Host) -> Self {
        self.host = host;
        self
    }

    /// The profile's variable, else zuisd's, else unset. The answer is always
    /// written into the command, because the environment of the pane is the
    /// engine's and may be anything.
    fn config_dir(
        &self,
        profile: &Profile,
        var: ConfigDirVar,
        home: &Path,
        agent_home: Option<&Path>,
    ) -> ConfigDir {
        let set = profile
            .env
            .iter()
            .rev()
            .find(|(key, _)| key == var.var)
            .map(|(_, value)| value)
            .or_else(|| {
                // zuisd's own variables name places on its machine, not in another runtime.
                let own = self.host.env.iter().find(|(key, _)| key == var.var);
                own.filter(|_| agent_home.is_none()).map(|(_, value)| value)
            })
            .filter(|value| !value.is_empty());
        let (path, explicit) = match set {
            // The agent runs in the home, so a relative path starts there.
            Some(value) => (home.join(value), true),
            None => (
                agent_home.unwrap_or(&self.host.user_home).join(var.default),
                false,
            ),
        };
        ConfigDir {
            path: path.to_string_lossy().into_owned(),
            explicit,
        }
    }

    pub fn with_timing(mut self, timing: Timing) -> Self {
        self.timing = timing;
        self
    }

    fn runtime(&self, binding: &Binding) -> Result<&Arc<dyn Runtime>, CoreError> {
        self.runtimes.get(&binding.runtime).ok_or_else(|| {
            CoreError::new(
                ErrorCode::EngineUnavailable,
                format!("no runtime {}", binding.runtime),
            )
        })
    }

    /// The bot's terminal record and the engine of its runtime.
    async fn terminal<'a>(
        &self,
        binding: &'a Binding,
    ) -> Result<(&'a TerminalBinding, Arc<dyn TerminalEngine>), CoreError> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let engine = self
            .runtime(binding)?
            .engine(&bot_ref(binding, terminal, config_path(terminal)))
            .await
            .map_err(|e| match e {
                // As it was when the engines were a list: not one of this kind.
                EngineError::NotFound => CoreError::new(
                    ErrorCode::EngineUnavailable,
                    format!("no engine {}", terminal.engine.0),
                ),
                e => engine_error(e),
            })?;
        Ok((terminal, engine))
    }

    /// The files of the bot, wherever it runs. `config_dir` is the one the
    /// agent is about to use or last used.
    async fn files(
        &self,
        binding: &Binding,
        config_dir: Option<&Path>,
    ) -> Result<Arc<dyn BotFiles>, CoreError> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        self.runtime(binding)?
            .files(&bot_ref(binding, terminal, config_dir))
            .await
            .map_err(engine_error)
    }

    /// The home with its links resolved, which is where a kind looks for what
    /// the agent saved. It is asked of the files once for each bot.
    async fn real_home(&self, binding: &Binding, files: &dyn BotFiles) -> PathBuf {
        let kept = || {
            self.real_homes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        if let Some((home, real)) = kept().get(&binding.bot)
            && *home == binding.home
        {
            return real.clone();
        }
        match files.realpath(&binding.home).await {
            Ok(real) => {
                kept().insert(binding.bot.clone(), (binding.home.clone(), real.clone()));
                real
            }
            // Not there yet: asked again next time.
            Err(_) => binding.home.clone(),
        }
    }

    /// The path of the bot's hook log.
    fn hook_log_path(
        &self,
        binding: &Binding,
        terminal: &TerminalBinding,
        config_dir: Option<&Path>,
    ) -> Result<PathBuf, CoreError> {
        let dir = self
            .runtime(binding)?
            .hook_log_dir(&bot_ref(binding, terminal, config_dir));
        Ok(dir.join(format!("{}.jsonl", terminal.label.0)))
    }

    async fn pane(
        &self,
        engine: &Arc<dyn TerminalEngine>,
        label: &BotLabel,
    ) -> Result<Found, CoreError> {
        let mut found = engine.find(label).await.map_err(engine_error)?;
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(CoreError::new(
                ErrorCode::BotMissing,
                "no pane has the bot's label",
            )),
            n => Err(CoreError::new(
                ErrorCode::BotAmbiguous,
                format!("{n} panes have the bot's label"),
            )),
        }
    }

    /// The bot's pane and what two looks at it say: ready only when both say
    /// so, with the gap between them. One look can miss a sign of work
    /// (@ref CORE-15).
    async fn settled(
        &self,
        engine: &Arc<dyn TerminalEngine>,
        terminal: &TerminalBinding,
        kind: Option<&Arc<dyn AgentKind>>,
    ) -> Result<(Found, Observed), CoreError> {
        let mut found = self.pane(engine, &terminal.label).await?;
        let mut seen = state::bot_state(engine, kind, &terminal.expect_process, &found).await;
        if seen.reason == StatusReason::Ready {
            sleep(self.timing.look_gap).await;
            found = self.pane(engine, &terminal.label).await?;
            seen = state::bot_state(engine, kind, &terminal.expect_process, &found).await;
        }
        Ok((found, seen))
    }

    fn kind_of(&self, binding: &Binding) -> Option<&Arc<dyn AgentKind>> {
        self.kinds.get(&binding.kind.0)
    }

    /// The reader of the bot's conversations, if its kind saves any that zuis
    /// can read.
    async fn store(&self, binding: &Binding) -> Option<Arc<dyn SessionStore>> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let kind = self.kind_of(binding)?;
        let bot = bot_ref(binding, terminal, config_path(terminal));
        self.runtime(binding)
            .ok()?
            .sessions(&bot, kind)
            .await
            .ok()?
    }

    /// Never answers a question the agent asks (@ref PRN-3).
    async fn wait_for_start(
        &self,
        engine: &Arc<dyn TerminalEngine>,
        label: &BotLabel,
        kind: &Arc<dyn AgentKind>,
        mode: &StartMode,
        mut session: SessionRef,
    ) -> Result<StartEnd, CoreError> {
        let began = Instant::now();
        let mut seen = false;
        loop {
            sleep(self.timing.poll).await;
            let mut gone = false;
            match engine.find(label).await.as_deref() {
                Ok([found]) => {
                    session = found.session.clone();
                    if runs(found, kind.process()) {
                        seen = true;
                        if kind.engine_agent().is_none() && !kind.reads_screen(StateHint::Idle) {
                            return Ok(StartEnd::Running(StatusReason::Unknown.into()));
                        }
                        let seen =
                            state::bot_state(engine, Some(kind), kind.process(), found).await;
                        if matches!(seen.reason, StatusReason::Ready | StatusReason::Blocked) {
                            return Ok(StartEnd::Running(seen));
                        }
                    } else {
                        // Right after typing, the shell is still there.
                        gone = seen
                            || (only_a_shell(&found.foreground)
                                && began.elapsed() >= self.timing.shell_grace);
                    }
                }
                Ok([]) => gone = true,
                Ok(_) => {
                    return Err(CoreError::new(
                        ErrorCode::BotAmbiguous,
                        "more than one pane has the bot's label",
                    ));
                }
                // A passing failure; the time limit still holds.
                Err(_) => {}
            }
            if gone || began.elapsed() >= self.timing.start {
                let screen = state::screen(engine, &session, &ScreenRequest::text(FAILURE_LINES))
                    .await
                    .map(|screen| screen.text)
                    .unwrap_or_default();
                if !gone {
                    return Ok(StartEnd::TimedOut(screen));
                }
                let code = match mode {
                    StartMode::Fresh => ErrorCode::StartFailed,
                    StartMode::Continue | StartMode::Resume(_) => ErrorCode::ContinueFailed,
                };
                return Err(
                    CoreError::new(code, "the agent exited while starting").with_detail(screen)
                );
            }
        }
    }

    async fn ask_to_exit(
        &self,
        engine: &Arc<dyn TerminalEngine>,
        kind: Option<&Arc<dyn AgentKind>>,
        terminal: &TerminalBinding,
        found: &Found,
    ) {
        let Some((kind, text)) = kind.and_then(|k| Some((k, k.exit_text()?))) else {
            return;
        };
        // Only when it surely reads input: text typed at a question picks an
        // answer.
        let takes = async |found: &Found| {
            let seen = state::bot_state(engine, Some(kind), &terminal.expect_process, found).await;
            matches!(seen.reason, StatusReason::Ready | StatusReason::Working)
        };
        if !takes(found).await {
            return;
        }
        sleep(self.timing.look_gap).await;
        let Ok(again) = self.pane(engine, &terminal.label).await else {
            return;
        };
        if !takes(&again).await {
            return;
        }
        // Text in the box would go with the command, also while it works.
        match state::visible(engine, &again.session).await {
            Ok(screen) if !kind.holds_draft(&screen) => {}
            _ => return,
        }
        if typing::command(engine, &again.session, text).await.is_err() {
            return;
        }
        let began = Instant::now();
        while began.elapsed() < self.timing.exit {
            sleep(self.timing.poll).await;
            match engine.find(&terminal.label).await.as_deref() {
                Ok([found]) if runs(found, &terminal.expect_process) => {}
                Err(_) => {}
                Ok(_) => return,
            }
        }
    }

    async fn running_pane(
        &self,
        engine: &Arc<dyn TerminalEngine>,
        terminal: &TerminalBinding,
    ) -> Result<Found, CoreError> {
        let found = self.pane(engine, &terminal.label).await?;
        if !runs(&found, &terminal.expect_process) {
            return Err(CoreError::new(
                ErrorCode::BotNotRunning,
                format!(
                    "pane runs {}, expected {}",
                    found.foreground.join(", "),
                    terminal.expect_process
                ),
            ));
        }
        Ok(found)
    }
}

#[async_trait]
impl AgentProvider for TerminalAgent {
    fn provider_kind(&self) -> &'static str {
        "terminal"
    }

    fn bind(&self, bot: &BotName, profile: &Profile, runtime: &RuntimeName) -> Option<NewAgent> {
        let kind = self.kinds.get(&profile.kind.0)?;
        let engine = self.runtimes.get(runtime)?.engine_kind()?;
        let random = uuid::Uuid::new_v4().simple().to_string();
        Some(NewAgent {
            agent: AgentBinding::Terminal(TerminalBinding {
                engine,
                label: BotLabel(format!("zuis-{bot}-{}", &random[..8])),
                expect_process: kind.process().to_owned(),
                agent_session: None,
                config_dir: None,
            }),
            instruction_file: kind.instruction_file().to_owned(),
        })
    }

    fn check_profile(&self, profile: &Profile, runtime: &RuntimeName) -> Result<(), CoreError> {
        // A runtime that has a home of its own (a container) cannot see the paths of zuisd's
        // machine. Refused: a config-dir variable of any kind when it is absolute, and a value
        // under zuisd's user home or its `ZUIS_HOME` (which is where `~/` goes). Any other
        // absolute value passes: it may be a path in the image. A value is one path, compared
        // by components; a list such as `PATH` is not split, so it passes.
        let Some(rt) = self.runtimes.get(runtime) else {
            return Ok(());
        };
        if rt.agent_home().is_none() {
            return Ok(());
        }
        let zuis_home = self
            .defaults
            .iter()
            .find(|(key, _)| key == "ZUIS_HOME")
            .map(|(_, value)| Path::new(value));
        let roots: Vec<&Path> = [Some(self.host.user_home.as_path()), zuis_home]
            .into_iter()
            .flatten()
            .filter(|root| root.parent().is_some())
            .collect();
        let config_vars: Vec<&str> = self
            .kinds
            .iter()
            .filter_map(|kind| kind.config_dir().map(|var| var.var))
            .collect();
        for (key, value) in &profile.env {
            let path = Path::new(value);
            let host = path.is_absolute()
                && (config_vars.contains(&key.as_str())
                    || roots.iter().any(|root| path.starts_with(root)));
            if host {
                return Err(CoreError::new(
                    ErrorCode::ProfileNotForRuntime,
                    format!(
                        "profile {} sets {key} to a path on the zuisd machine, which a {runtime} \
                         bot cannot see; use a path relative to the bot's home, or leave it out",
                        profile.name
                    ),
                ));
            }
        }
        Ok(())
    }

    async fn start(
        &self,
        binding: &Binding,
        profile: &Profile,
        mode: StartMode,
    ) -> Result<Started, CoreError> {
        let (terminal, engine) = self.terminal(binding).await?;
        self.check_profile(profile, &binding.runtime)?;
        // The profile may have been changed to another kind since create.
        let kind = self
            .kind_of(binding)
            .filter(|_| profile.kind == binding.kind)
            .ok_or_else(|| {
                CoreError::new(
                    ErrorCode::ProfileUnknownKind,
                    format!("profile {} no longer fits this bot", profile.name),
                )
            })?;
        // A conversation stays where it was written.
        let config = kind.config_dir().map(|var| {
            let config = match (&mode, &terminal.config_dir) {
                (StartMode::Fresh, _) | (_, None) => {
                    let agent_home = self.runtime(binding).ok().and_then(|r| r.agent_home());
                    self.config_dir(profile, var, &binding.home, agent_home.as_deref())
                }
                (_, Some(stored)) => stored.clone(),
            };
            (var, config)
        });
        let dir = config.as_ref().map(|(_, c)| PathBuf::from(&c.path));
        let files = self.files(binding, dir.as_deref()).await?;
        // The program reads its option at its start, so this holds for the run.
        let can_steer = can_steer(&**kind, &*files, dir.as_deref()).await;
        let home = self.real_home(binding, &*files).await;
        let at = Where {
            config_dir: dir.as_deref(),
            home: &home,
            files: &*files,
        };
        let hook_log = self.hook_log_path(binding, terminal, dir.as_deref())?;
        let mut terminal = terminal.clone();
        if mode == StartMode::Continue
            && let Some(store) = kind.sessions()
        {
            let log = match store.hook_log() {
                Some(hook) => hook.read(&*files, &hook_log).await,
                None => None,
            };
            let stored = terminal.agent_session.as_deref();
            let id = store
                .resumable(at, log.as_deref(), stored)
                .await
                .ok_or_else(|| {
                    CoreError::new(
                        ErrorCode::NoSession,
                        "there is no saved session to continue",
                    )
                })?;
            terminal.agent_session = Some(id);
        }
        let new_id = uuid::Uuid::new_v4().to_string();
        let launch = kind.launch(&LaunchInput {
            profile,
            conversation: match (&mode, &terminal.agent_session) {
                (StartMode::Fresh, _) => Conversation::New(&new_id),
                (StartMode::Resume(id), _) => Conversation::Resume(id.as_str()),
                (StartMode::Continue, Some(id)) => Conversation::Resume(id),
                (StartMode::Continue, None) => Conversation::Continue,
            },
            hook_log: &hook_log,
            bot: binding.bot.as_str(),
        })?;
        let (mut argv, mut env, agent_session) = (launch.argv, launch.env, launch.session);
        // So that the CLI the agent runs names the bot it runs in (@ref CORE-8).
        env.retain(|(key, _)| key != ZUIS_BOT);
        env.insert(0, (ZUIS_BOT.to_owned(), binding.bot.to_string()));
        for (key, value) in &self.defaults {
            if key != ZUIS_BOT && !env.iter().any(|(set, _)| set == key) {
                env.push((key.clone(), value.clone()));
            }
        }
        if let StartMode::Resume(id) = &mode {
            let found = match kind.sessions() {
                Some(store) => store.exists(at, id.as_str()).await,
                None => false,
            };
            if !found {
                return Err(CoreError::new(
                    ErrorCode::SessionNotFound,
                    format!("{} has no session {}", binding.bot, id.as_str()),
                ));
            }
        }
        let config = config.map(|(var, config)| {
            env.retain(|(key, _)| key != var.var);
            if config.explicit {
                env.push((var.var.to_owned(), config.path.clone()));
            } else {
                let unset = ["env", "-u", var.var].map(str::to_owned);
                argv.splice(0..0, unset);
            }
            config
        });
        let config_explicit = config.as_ref().is_some_and(|c| c.explicit);
        let auto_trust = self
            .settings
            .as_ref()
            .is_some_and(|s| s.settings().auto_trust);
        let bot = bot_ref(binding, &terminal, dir.as_deref());
        let runtime = self.runtime(binding)?;
        let trust = dir.as_deref().filter(|_| auto_trust).and_then(|dir| {
            let agent_home = runtime.agent_home();
            let user_home = agent_home.as_deref().unwrap_or(&self.host.user_home);
            kind.trust_file(dir, config_explicit, user_home)
        });
        // What the runtime puts in the environment: its own values, and credentials as files.
        let extra = runtime.agent_env(&bot, &binding.profile)?;
        for (key, value) in extra.set {
            env.retain(|(set, _)| *set != key);
            env.push((key, value));
        }
        let env_from_file = extra.from_files;
        env.retain(|(key, _)| !env_from_file.iter().any(|(file, _)| file == key));
        command_line(&env, &env_from_file, &argv)?;

        // A new token at every start: the one the runner of an earlier start had is void.
        let ctx = if runtime.has_runner() {
            let tokens = self.tokens.as_ref().ok_or_else(|| {
                CoreError::new(ErrorCode::Internal, "no store for the tokens of runners")
            })?;
            StartContext {
                runner_token: Some(tokens.issue(&binding.bot).await?),
                profile: Some(binding.profile.clone()),
                config_explicit,
                trust,
            }
        } else {
            StartContext {
                profile: Some(binding.profile.clone()),
                config_explicit,
                trust,
                ..StartContext::default()
            }
        };
        runtime.start(&bot, &ctx).await?;
        if let Some(command) = program_of(&argv) {
            runtime.check_command(&bot, command).await?;
        }
        let panes = engine.find(&terminal.label).await.map_err(engine_error)?;
        match panes.as_slice() {
            [] => {}
            [pane] if runs(pane, kind.process()) => {
                return Err(CoreError::new(
                    ErrorCode::BotRunning,
                    format!("{} is running", binding.bot),
                ));
            }
            [pane] if only_a_shell(&pane.foreground) => {}
            [pane] => {
                return Err(CoreError::new(
                    ErrorCode::StartFailed,
                    format!(
                        "the bot's pane runs {}; nothing was typed",
                        pane.foreground.join(", ")
                    ),
                ));
            }
            _ => {
                return Err(CoreError::new(
                    ErrorCode::BotAmbiguous,
                    "more than one pane has the bot's label",
                ));
            }
        }
        let spec = SessionSpec {
            label: terminal.label.clone(),
            cwd: binding.home.clone(),
            env,
            env_from_file,
            argv,
        };
        let store = kind.sessions();
        if let Some(log) = store.as_deref().and_then(|s| s.hook_log()) {
            log.clear(&*files, &hook_log).await.map_err(|e| {
                CoreError::new(
                    ErrorCode::Internal,
                    format!("cannot make the hook log: {e}"),
                )
            })?;
        }
        let pane = engine.start_session(&spec).await.map_err(engine_error)?;
        let end = self
            .wait_for_start(&engine, &terminal.label, kind, &mode, pane.session)
            .await?;
        Ok(Started {
            agent: AgentBinding::Terminal(TerminalBinding {
                agent_session,
                config_dir: config,
                ..terminal
            }),
            end,
            can_steer,
        })
    }

    async fn stop(&self, binding: &Binding) -> Result<Option<String>, CoreError> {
        let (terminal, engine) = self.terminal(binding).await?;
        let panes = match engine.find(&terminal.label).await {
            // Without a server there is nothing to close.
            Err(EngineError::NoServer(_)) => return Ok(None),
            found => found.map_err(engine_error)?,
        };
        match panes.as_slice() {
            [] => return Ok(None),
            [pane] => {
                self.ask_to_exit(&engine, self.kind_of(binding), terminal, pane)
                    .await;
            }
            _ => {
                return Err(CoreError::new(
                    ErrorCode::BotAmbiguous,
                    "more than one pane has the bot's label",
                ));
            }
        }
        // Looked up again: waiting takes time and pane ids are reused.
        let closed = match engine.find(&terminal.label).await.as_deref() {
            Ok([pane]) => engine.stop_session(&pane.session).await,
            Ok(_) => Ok(()),
            Err(e) => Err(e.clone()),
        };
        let note = match closed {
            Ok(()) | Err(EngineError::NotFound | EngineError::NoServer(_)) => None,
            Err(e) => Some(format!("the pane could not be closed: {e}")),
        };
        // Then the place the agent ran in.
        let place = self
            .runtime(binding)?
            .stop(&bot_ref(binding, terminal, config_path(terminal)))
            .await;
        Ok(note.or_else(|| {
            place
                .err()
                .map(|e| format!("the place could not be stopped: {e}"))
        }))
    }

    async fn follow(&self, binding: &Binding) -> Option<AgentBinding> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let kind = self.kind_of(binding)?;
        // What such a program last answered stands once it is stopped.
        if kind.session_query().is_some() && binding.lifecycle != Lifecycle::Started {
            return None;
        }
        let store = self.store(binding).await?;
        let files = self.files(binding, config_path(terminal)).await.ok()?;
        let hook_log = self
            .hook_log_path(binding, terminal, config_path(terminal))
            .ok()?;
        let log = match store.hook_log() {
            Some(hook) => hook.read(&*files, &hook_log).await,
            None => None,
        };
        let home = self.real_home(binding, &*files).await;
        let at = Where {
            config_dir: config_path(terminal),
            home: &home,
            files: &*files,
        };
        let stored = terminal.agent_session.as_deref();
        let session = store.current(at, log.as_deref(), stored).await?;
        (terminal.agent_session.as_ref() != Some(&session)).then(|| {
            AgentBinding::Terminal(TerminalBinding {
                agent_session: Some(session),
                ..terminal.clone()
            })
        })
    }

    async fn last_write(&self, binding: &Binding) -> Option<Timestamp> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let files = self.files(binding, config_path(terminal)).await.ok()?;
        let home = self.real_home(binding, &*files).await;
        let at = Where {
            config_dir: Some(config_path(terminal)?),
            home: &home,
            files: &*files,
        };
        let id = terminal.agent_session.as_ref()?;
        let (_, at) = self.store(binding).await?.stamp(at, id).await?;
        Some(at.into())
    }

    fn asks_after(&self, binding: &Binding, sent: &str) -> bool {
        self.kind_of(binding)
            .and_then(|kind| kind.session_query())
            .is_some_and(|query| query.starts_conversation(sent))
    }

    async fn ask_session(&self, binding: &Binding, sent: Option<&str>) -> Option<AgentBinding> {
        let kind = self.kind_of(binding)?;
        let query = kind.session_query()?;
        if sent.is_some_and(|message| !query.starts_conversation(message)) {
            return None;
        }
        let (terminal, engine) = self.terminal(binding).await.ok()?;
        let ready = async || {
            let (found, seen) = self.settled(&engine, terminal, Some(kind)).await.ok()?;
            (seen.reason == StatusReason::Ready).then_some(found)
        };
        let began = Instant::now();
        // A new conversation takes a moment. Before a stop there is no waiting:
        // what cannot be asked now is found in the files.
        let found = loop {
            if sent.is_some() {
                sleep(self.timing.poll).await;
            }
            match ready().await {
                Some(found) => break found,
                None if sent.is_some() && began.elapsed() < self.timing.answer => {}
                None => return None,
            }
        };
        typing::command(&engine, &found.session, query.command())
            .await
            .ok()?;
        let began = Instant::now();
        while began.elapsed() < self.timing.answer {
            sleep(self.timing.poll).await;
            let request = ScreenRequest::text(ANSWER_LINES);
            let Ok(screen) = state::screen(&engine, &found.session, &request).await else {
                continue;
            };
            let answer = query.answer(&screen.text).filter(|id| {
                // After a new conversation was asked for, the old id is an old answer.
                sent.is_none() || terminal.agent_session.as_ref() != Some(id)
            });
            if let Some(id) = answer {
                return Some(AgentBinding::Terminal(TerminalBinding {
                    agent_session: Some(id),
                    ..terminal.clone()
                }));
            }
        }
        None
    }

    fn kept_name(&self, binding: &Binding) -> Option<String> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let runtime = self.runtime(binding).ok()?;
        runtime.kept_name(&bot_ref(binding, terminal, config_path(terminal)))
    }

    async fn forget(&self, binding: &Binding) -> Option<Removal> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let Ok(runtime) = self.runtime(binding) else {
            return None;
        };
        let bot = bot_ref(binding, terminal, config_path(terminal));
        if let Some(store) = self.store(binding).await
            && let Some(log) = store.hook_log()
        {
            log.forget(
                &runtime
                    .hook_log_dir(&bot)
                    .join(format!("{}.jsonl", terminal.label.0)),
            );
        }
        // What the runtime could not remove is a note too: the bot is gone all the same.
        let note = match runtime.destroy(&bot).await {
            Ok(left) => left.map(Removal::from),
            Err(e) => Some(Removal {
                detail: format!(
                    "what the runtime made for it was not removed: {}",
                    e.message
                ),
                volume: None,
            }),
        };
        if let Some(tokens) = &self.tokens {
            tokens.void(&binding.bot).await;
        }
        note
    }

    async fn transcript(&self, binding: &Binding, window: Window) -> Result<Transcript, CoreError> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let store = self
            .store(binding)
            .await
            .ok_or_else(|| unsupported("a transcript of this kind of agent"))?;
        let session_id = terminal.agent_session.clone();
        let (Some(config), Some(id)) = (&terminal.config_dir, session_id.clone()) else {
            return Ok(Transcript {
                session_id,
                ..Transcript::default()
            });
        };
        let config = PathBuf::from(&config.path);
        let files = self.files(binding, Some(&config)).await?;
        let home = self.real_home(binding, &*files).await;
        let at = Where {
            config_dir: Some(&config),
            home: &home,
            files: &*files,
        };
        let mut transcript = store.transcript(at, &id, window).await?;
        transcript.session_id = session_id;
        Ok(transcript)
    }

    async fn transcript_stamp(&self, binding: &Binding) -> Result<TranscriptStamp, CoreError> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let Some(store) = self.store(binding).await else {
            return Ok(TranscriptStamp::default());
        };
        let session_id = terminal.agent_session.clone();
        let file = match (config_path(terminal), &session_id) {
            (Some(config), Some(id)) => {
                let files = self.files(binding, Some(config)).await?;
                let home = self.real_home(binding, &*files).await;
                let at = Where {
                    config_dir: Some(config),
                    home: &home,
                    files: &*files,
                };
                store.stamp(at, id).await
            }
            _ => None,
        };
        Ok(TranscriptStamp { session_id, file })
    }

    async fn sessions(&self, binding: &Binding) -> Result<Vec<SessionSummary>, CoreError> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let store = self
            .store(binding)
            .await
            .ok_or_else(|| unsupported("the sessions of this kind of agent"))?;
        let Some(config) = config_path(terminal) else {
            return Ok(Vec::new());
        };
        let files = self.files(binding, Some(config)).await?;
        let home = self.real_home(binding, &*files).await;
        let at = Where {
            config_dir: Some(config),
            home: &home,
            files: &*files,
        };
        let active = terminal.agent_session.as_ref();
        let mut found = store.list(at).await;
        for session in &mut found {
            session.is_active = active == Some(&session.id);
        }
        Ok(found)
    }

    fn check_message(&self, text: &str) -> Result<(), CoreError> {
        if clean_text(text).text.is_empty() {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                "nothing left after removing control characters",
            ));
        }
        Ok(())
    }

    async fn prepare(&self, binding: &Binding) -> Result<Ready, CoreError> {
        let (terminal, engine) = self.terminal(binding).await?;
        let (found, seen) = self
            .settled(&engine, terminal, self.kind_of(binding))
            .await?;
        let refuse = |code, why: &str| Err(CoreError::new(code, format!("{}: {why}", binding.bot)));
        match seen.reason {
            StatusReason::Ready => {}
            StatusReason::NotRunning => {
                return refuse(ErrorCode::BotNotRunning, "the agent is not running");
            }
            StatusReason::Blocked => {
                return refuse(ErrorCode::BotBlocked, blocked_by(seen.waiting_for));
            }
            StatusReason::Working => return refuse(ErrorCode::BotWorking, "still working"),
            _ => return refuse(ErrorCode::BotNotReady, "not ready for a message"),
        }
        Ok(Ready {
            session: found.session.0,
        })
    }

    async fn glance(&self, binding: &Binding) -> Result<Glance, CoreError> {
        let (terminal, engine) = self.terminal(binding).await?;
        let found = self.pane(&engine, &terminal.label).await?;
        let session = found.session.0.clone();
        let nothing = |turn| {
            Ok(Glance {
                session: session.clone(),
                turn,
                composer: Composer::Unreadable,
                seen_working: false,
            })
        };
        if !runs(&found, &terminal.expect_process) {
            return nothing(Turn::NotRunning);
        }
        let Some(kind) = self.kind_of(binding) else {
            return nothing(Turn::Unsettled);
        };
        // The hint of a card comes late, and a key at a card answers it.
        let screen = state::visible(&engine, &found.session)
            .await
            .map_err(engine_error)?;
        let composer = if !kind.has_composer(&screen) {
            Composer::Unreadable
        } else if kind.holds_draft(&screen) {
            Composer::Text
        } else {
            Composer::Empty
        };
        let seen = kind.screen_reason(&screen);
        let seen_working = seen.is_some_and(|seen| seen.reason == StatusReason::Working);
        let expected = kind.engine_agent();
        let named = expected.is_some() && found.agent.as_deref() == expected;
        let turn = match turn_of(found.hint, seen) {
            Turn::Working | Turn::Ready if !named => Turn::Unsettled,
            turn => turn,
        };
        Ok(Glance {
            session,
            turn,
            composer,
            seen_working,
        })
    }

    fn turn_keys(&self, binding: &Binding) -> Result<TurnKeys, CoreError> {
        let kind = self
            .kind_of(binding)
            .ok_or_else(|| unsupported("an interrupt of this kind of agent"))?;
        Ok(TurnKeys {
            interrupt: kind.interrupt_key(),
            needs_empty_box: kind.interrupt_clears_box(),
            clear: kind.clear_key(),
        })
    }

    async fn press(&self, binding: &Binding, session: &str, key: Key) -> Result<(), CoreError> {
        let (_, engine) = self.terminal(binding).await?;
        let session = SessionRef(session.to_owned());
        engine
            .send_keys(&session, &[Input::Key(key)])
            .await
            .map_err(engine_error)
    }

    async fn type_in(
        &self,
        binding: &Binding,
        ready: &Ready,
        text: &str,
        from_bot: Option<&BotName>,
    ) -> Result<Delivery, CoreError> {
        let (_, engine) = self.terminal(binding).await?;
        self.check_message(text)?;
        // After the gate and the cleaning, and not counted in the size (@ref CORE-4).
        let cleaned = clean_text(text);
        let session = SessionRef(ready.session.clone());
        let from = from_bot.map(BotName::as_str);
        let (outcome, detail) = match typing::message(&engine, &session, &cleaned.text, from).await
        {
            Ok(()) => (SendOutcome::Delivered, None),
            // Never sent again from here: the text may already be there (@ref PRN-5).
            Err(e @ (EngineError::Timeout | EngineError::Lost)) => {
                (SendOutcome::Uncertain, Some(e.to_string()))
            }
            Err(e) => return Err(engine_error(e)),
        };
        Ok(Delivery {
            outcome,
            bytes: cleaned.text.len(),
            removed_chars: cleaned.removed,
            detail,
        })
    }

    async fn runtime_gone(&self, binding: &Binding) -> Option<Missing> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let runtime = self.runtime(binding).ok()?;
        let bot = bot_ref(binding, terminal, config_path(terminal));
        match runtime.status(&bot).await {
            RuntimeStatus::Gone(missing) => Some(missing),
            _ => None,
        }
    }

    async fn observe(&self, binding: &Binding) -> Observed {
        let Ok((terminal, engine)) = self.terminal(binding).await else {
            return StatusReason::Unavailable.into();
        };
        let bot = bot_ref(binding, terminal, config_path(terminal));
        let status = match self.runtime(binding) {
            Ok(runtime) => runtime.status(&bot).await,
            Err(_) => return StatusReason::Unavailable.into(),
        };
        match status {
            RuntimeStatus::Running => {}
            RuntimeStatus::Exited | RuntimeStatus::Missing => return StatusReason::Missing.into(),
            RuntimeStatus::Gone(_) => return StatusReason::Gone.into(),
            RuntimeStatus::Unavailable => return StatusReason::Unavailable.into(),
        }
        match engine.find(&terminal.label).await.as_deref() {
            // A server that is gone took its panes with it.
            Ok([]) | Err(EngineError::NoServer(_)) => StatusReason::Missing.into(),
            Err(_) => StatusReason::Unavailable.into(),
            Ok([found]) => {
                let kind = self.kind_of(binding);
                state::bot_state(&engine, kind, &terminal.expect_process, found).await
            }
            Ok(_) => StatusReason::Ambiguous.into(),
        }
    }

    async fn peek(
        &self,
        binding: &Binding,
        request: &ScreenRequest,
    ) -> Result<ScreenText, CoreError> {
        let (terminal, engine) = self.terminal(binding).await?;
        let found = self.pane(&engine, &terminal.label).await?;
        state::screen(&engine, &found.session, request)
            .await
            .map_err(engine_error)
    }

    fn control(&self) -> Option<&dyn TerminalControl> {
        Some(self)
    }
}

#[async_trait]
impl TerminalControl for TerminalAgent {
    async fn resize(&self, binding: &Binding, size: PaneSize) -> Result<(), CoreError> {
        let (terminal, engine) = self.terminal(binding).await?;
        let found = self.running_pane(&engine, terminal).await?;
        engine
            .resize(&found.session, size)
            .await
            .map_err(engine_error)
    }

    /// No check of the hint: keys are how a person answers a dialog (@ref CORE-5).
    async fn send_keys(
        &self,
        binding: &Binding,
        keys: &[Input],
        _epoch: u32,
    ) -> Result<(), CoreError> {
        let (terminal, engine) = self.terminal(binding).await?;
        let refused = self.kind_of(binding).and_then(|kind| {
            keys.iter().find_map(|input| match input {
                Input::Key(key) => kind.refused_keys().iter().find(|r| r.key == *key),
                Input::Text(_) => None,
            })
        });
        if let Some(refused) = refused {
            return Err(CoreError::new(
                ErrorCode::KeyNotAllowed,
                format!("{}; nothing was typed", refused.why),
            ));
        }
        let found = self.running_pane(&engine, terminal).await?;
        engine
            .send_keys(&found.session, keys)
            .await
            .map_err(|e| match e {
                EngineError::Timeout | EngineError::Lost => {
                    let mut error = CoreError::new(
                        ErrorCode::EngineFailed,
                        format!("the keys may have arrived: {e}"),
                    );
                    error.retry_safe = false;
                    error
                }
                e => engine_error(e),
            })
    }
}

/// The program an argv runs, past the `env -u VAR` that may lead it.
fn program_of(argv: &[String]) -> Option<&str> {
    let mut rest = argv;
    while let [first, flag, _, tail @ ..] = rest
        && first == "env"
        && flag == "-u"
    {
        rest = tail;
    }
    rest.first().map(String::as_str)
}
