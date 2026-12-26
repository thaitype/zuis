//! The agent provider for agents in a terminal, and the only caller of
//! [`TerminalEngine`]. Every write checks the pane first: text typed after an
//! agent has gone is run by the shell (PRN-2).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::{Instant, sleep};

use super::{
    AgentKind, BotLabel, ConfigDir, ConfigDirVar, Conversation, EngineError, Found, KindTable,
    LaunchInput, SessionRef, SessionSpec, SessionStore, StateHint, TerminalBinding, TerminalEngine,
    Where, clean_text, command_line, only_a_shell,
};
use crate::Timestamp;
use crate::binding::{AgentBinding, Binding, Lifecycle};
use crate::command::{PaneSize, ScreenRequest, ScreenText};
use crate::error::{CoreError, ErrorCode};
use crate::files::{BotFiles, NoFiles};
use crate::key::Input;
use crate::name::BotName;
use crate::profile::Profile;
use crate::provider::{
    AgentProvider, NewAgent, StartEnd, StartMode, Started, TerminalControl, unsupported,
};
use crate::status::{Delivery, SendOutcome, StatusReason};
use crate::transcript::{SessionSummary, Transcript, TranscriptStamp, Window};

/// The variable that names the bot to the program inside it (CORE-8).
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
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(100),
            start: Duration::from_secs(30),
            exit: Duration::from_secs(20),
            shell_grace: Duration::from_secs(5),
            answer: Duration::from_secs(5),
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
    /// The first engine gets new bots.
    engines: Vec<Arc<dyn TerminalEngine>>,
    kinds: KindTable,
    timing: Timing,
    host: Host,
    /// Variables every start sets unless the profile sets them (CORE-8).
    defaults: Vec<(String, String)>,
    /// The files of every bot (R2d: from its runtime).
    files: Arc<dyn BotFiles>,
}

fn runs(found: &Found, process: &str) -> bool {
    found.foreground.iter().any(|p| p == process)
}

/// The conversations' directory the last start used.
fn config_path(terminal: &TerminalBinding) -> Option<&Path> {
    terminal.config_dir.as_ref().map(|c| Path::new(&c.path))
}

/// Screen lines a kind that reads the screen is given.
const STATUS_LINES: u16 = 100;
/// Screen lines kept with a failed start.
const FAILURE_LINES: u16 = 200;

fn engine_error(error: EngineError) -> CoreError {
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
    pub fn new(engines: Vec<Arc<dyn TerminalEngine>>, kinds: KindTable) -> Self {
        Self {
            engines,
            kinds,
            timing: Timing::default(),
            host: Host {
                user_home: PathBuf::from("/"),
                env: Vec::new(),
            },
            defaults: Vec::new(),
            files: Arc::new(NoFiles),
        }
    }

    /// The files the kinds read, in place of none.
    #[must_use]
    pub fn with_files(mut self, files: Arc<dyn BotFiles>) -> Self {
        self.files = files;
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
    fn config_dir(&self, profile: &Profile, var: ConfigDirVar, home: &Path) -> ConfigDir {
        let set = profile
            .env
            .iter()
            .rev()
            .find(|(key, _)| key == var.var)
            .map(|(_, value)| value)
            .or_else(|| {
                let own = self.host.env.iter().find(|(key, _)| key == var.var);
                own.map(|(_, value)| value)
            })
            .filter(|value| !value.is_empty());
        let (path, explicit) = match set {
            // The agent runs in the home, so a relative path starts there.
            Some(value) => (home.join(value), true),
            None => (self.host.user_home.join(var.default), false),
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

    fn terminal<'a>(
        &'a self,
        binding: &'a Binding,
    ) -> Result<(&'a TerminalBinding, &'a Arc<dyn TerminalEngine>), CoreError> {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        let engine = self
            .engines
            .iter()
            .find(|e| e.kind() == terminal.engine)
            .ok_or_else(|| {
                CoreError::new(
                    ErrorCode::EngineUnavailable,
                    format!("no engine {}", terminal.engine.0),
                )
            })?;
        Ok((terminal, engine))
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

    fn kind_of(&self, binding: &Binding) -> Option<&Arc<dyn AgentKind>> {
        self.kinds.get(&binding.kind.0)
    }

    /// The bot's kind, if it saves conversations zuis can read.
    fn store(&self, binding: &Binding) -> Option<&dyn SessionStore> {
        self.kind_of(binding)?.sessions()
    }

    /// Ready needs the process, the engine's agent name and an idle hint. A
    /// hint alone can stay "idle" after the agent has exited.
    async fn assess(
        &self,
        engine: &Arc<dyn TerminalEngine>,
        kind: Option<&Arc<dyn AgentKind>>,
        expect_process: &str,
        found: &Found,
    ) -> StatusReason {
        if !runs(found, expect_process) {
            return StatusReason::NotRunning;
        }
        let Some(kind) = kind else {
            return StatusReason::Unknown;
        };
        if kind.reads_screen() {
            let request = ScreenRequest::text(STATUS_LINES);
            // A screen that cannot be read says nothing about being ready.
            let Ok(screen) = engine.peek(&found.session, &request).await else {
                return StatusReason::Unknown;
            };
            match kind.screen_reason(&screen.text) {
                // The engine saw a question that the screen does not show.
                Some(StatusReason::Unknown) if found.hint == StateHint::Blocked => {
                    return StatusReason::Blocked;
                }
                Some(reason) => return reason,
                None => {}
            }
        }
        let expected = kind.engine_agent();
        if expected.is_none() || found.agent.as_deref() != expected {
            return StatusReason::Unknown;
        }
        match found.hint {
            StateHint::Idle => StatusReason::Ready,
            StateHint::Working => StatusReason::Working,
            StateHint::Blocked => StatusReason::Blocked,
            StateHint::Unknown => StatusReason::Unknown,
        }
    }

    /// Never answers a question the agent asks (PRN-3).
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
                        if kind.engine_agent().is_none() && !kind.reads_screen() {
                            return Ok(StartEnd::Running(StatusReason::Unknown));
                        }
                        let reason = self.assess(engine, Some(kind), kind.process(), found).await;
                        if matches!(reason, StatusReason::Ready | StatusReason::Blocked) {
                            return Ok(StartEnd::Running(reason));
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
                let screen = engine
                    .peek(&session, &ScreenRequest::text(FAILURE_LINES))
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
        // Only when it surely reads input: text typed at a question picks an
        // answer.
        let reason = self
            .assess(engine, kind, &terminal.expect_process, found)
            .await;
        if !matches!(reason, StatusReason::Ready | StatusReason::Working) {
            return;
        }
        let Some(text) = kind.and_then(|k| k.exit_text()) else {
            return;
        };
        if engine.submit(&found.session, text).await.is_err() {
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

    fn bind(&self, bot: &BotName, profile: &Profile) -> Option<NewAgent> {
        let kind = self.kinds.get(&profile.kind.0)?;
        let engine = self.engines.first()?.kind();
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

    async fn start(
        &self,
        binding: &Binding,
        profile: &Profile,
        mode: StartMode,
    ) -> Result<Started, CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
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
                (StartMode::Fresh, _) | (_, None) => self.config_dir(profile, var, &binding.home),
                (_, Some(stored)) => stored.clone(),
            };
            (var, config)
        });
        let dir = config.as_ref().map(|(_, c)| PathBuf::from(&c.path));
        let at = Where {
            config_dir: dir.as_deref(),
            home: &binding.home,
            files: &*self.files,
        };
        let mut terminal = terminal.clone();
        if mode == StartMode::Continue
            && let Some(store) = kind.sessions()
        {
            let log = match store.hook_log() {
                Some(hook) => hook.read(&*self.files, &terminal.label.0).await,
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
            label: &terminal.label.0,
            bot: binding.bot.as_str(),
        })?;
        let (mut argv, mut env, agent_session) = (launch.argv, launch.env, launch.session);
        // So that the CLI the agent runs names the bot it runs in (CORE-8).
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
        command_line(&env, &argv)?;

        engine.ensure_running().await.map_err(engine_error)?;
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
            argv,
        };
        if let Some(log) = kind.sessions().and_then(|s| s.hook_log()) {
            log.clear(&*self.files, &terminal.label.0)
                .await
                .map_err(|e| {
                    CoreError::new(
                        ErrorCode::Internal,
                        format!("cannot make the hook log: {e}"),
                    )
                })?;
        }
        let pane = engine.start_session(&spec).await.map_err(engine_error)?;
        let end = self
            .wait_for_start(engine, &terminal.label, kind, &mode, pane.session)
            .await?;
        Ok(Started {
            agent: AgentBinding::Terminal(TerminalBinding {
                agent_session,
                config_dir: config,
                ..terminal
            }),
            end,
        })
    }

    async fn stop(&self, binding: &Binding) -> Result<Option<String>, CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
        let panes = match engine.find(&terminal.label).await {
            // Without a server there is nothing to close.
            Err(EngineError::NoServer(_)) => return Ok(None),
            found => found.map_err(engine_error)?,
        };
        match panes.as_slice() {
            [] => return Ok(None),
            [pane] => {
                self.ask_to_exit(engine, self.kind_of(binding), terminal, pane)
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
        Ok(match closed {
            Ok(()) | Err(EngineError::NotFound | EngineError::NoServer(_)) => None,
            Err(e) => Some(format!("the pane could not be closed: {e}")),
        })
    }

    async fn follow(&self, binding: &Binding) -> Option<AgentBinding> {
        let (terminal, _) = self.terminal(binding).ok()?;
        let kind = self.kind_of(binding)?;
        // What such a program last answered stands once it is stopped.
        if kind.session_query().is_some() && binding.lifecycle != Lifecycle::Started {
            return None;
        }
        let store = kind.sessions()?;
        let log = match store.hook_log() {
            Some(hook) => hook.read(&*self.files, &terminal.label.0).await,
            None => None,
        };
        let at = Where {
            config_dir: config_path(terminal),
            home: &binding.home,
            files: &*self.files,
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
        let (terminal, _) = self.terminal(binding).ok()?;
        let at = Where {
            config_dir: Some(config_path(terminal)?),
            home: &binding.home,
            files: &*self.files,
        };
        let id = terminal.agent_session.as_ref()?;
        let (_, at) = self.store(binding)?.stamp(at, id).await?;
        Some(at.into())
    }

    async fn ask_session(&self, binding: &Binding, sent: Option<&str>) -> Option<AgentBinding> {
        let kind = self.kind_of(binding)?;
        let query = kind.session_query()?;
        if sent.is_some_and(|message| !query.starts_conversation(message)) {
            return None;
        }
        let (terminal, engine) = self.terminal(binding).ok()?;
        let ready = async || {
            let found = self.pane(engine, &terminal.label).await.ok()?;
            let reason = self
                .assess(engine, Some(kind), &terminal.expect_process, &found)
                .await;
            (reason == StatusReason::Ready).then_some(found)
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
        engine.submit(&found.session, query.command()).await.ok()?;
        let began = Instant::now();
        while began.elapsed() < self.timing.answer {
            sleep(self.timing.poll).await;
            let request = ScreenRequest::text(STATUS_LINES);
            let Ok(screen) = engine.peek(&found.session, &request).await else {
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

    async fn forget(&self, binding: &Binding) {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        if let Some(log) = self.store(binding).and_then(|s| s.hook_log()) {
            log.remove(&terminal.label.0).await;
        }
    }

    async fn transcript(&self, binding: &Binding, window: Window) -> Result<Transcript, CoreError> {
        let (terminal, _) = self.terminal(binding)?;
        let store = self
            .kind_of(binding)
            .and_then(|kind| kind.sessions())
            .ok_or_else(|| unsupported("a transcript of this kind of agent"))?;
        let session_id = terminal.agent_session.clone();
        let (Some(config), Some(id)) = (&terminal.config_dir, session_id.clone()) else {
            return Ok(Transcript {
                session_id,
                ..Transcript::default()
            });
        };
        let config = PathBuf::from(&config.path);
        let at = Where {
            config_dir: Some(&config),
            home: &binding.home,
            files: &*self.files,
        };
        let mut transcript = store.transcript(at, &id, window).await?;
        transcript.session_id = session_id;
        Ok(transcript)
    }

    async fn transcript_stamp(&self, binding: &Binding) -> Result<TranscriptStamp, CoreError> {
        let (terminal, _) = self.terminal(binding)?;
        let Some(store) = self.store(binding) else {
            return Ok(TranscriptStamp::default());
        };
        let session_id = terminal.agent_session.clone();
        let file = match (config_path(terminal), &session_id) {
            (Some(config), Some(id)) => {
                let at = Where {
                    config_dir: Some(config),
                    home: &binding.home,
                    files: &*self.files,
                };
                store.stamp(at, id).await
            }
            _ => None,
        };
        Ok(TranscriptStamp { session_id, file })
    }

    async fn sessions(&self, binding: &Binding) -> Result<Vec<SessionSummary>, CoreError> {
        let (terminal, _) = self.terminal(binding)?;
        let store = self
            .kind_of(binding)
            .and_then(|kind| kind.sessions())
            .ok_or_else(|| unsupported("the sessions of this kind of agent"))?;
        let Some(config) = config_path(terminal) else {
            return Ok(Vec::new());
        };
        let at = Where {
            config_dir: Some(config),
            home: &binding.home,
            files: &*self.files,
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

    async fn send(
        &self,
        binding: &Binding,
        text: &str,
        from_bot: Option<&BotName>,
    ) -> Result<Delivery, CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
        self.check_message(text)?;
        let cleaned = clean_text(text);
        let found = self.pane(engine, &terminal.label).await?;
        // After the gate and the cleaning, and not counted in the size (CORE-4).
        let typed = crate::sender_text(&cleaned.text, from_bot.map(BotName::as_str));
        let refuse = |code, why: &str| Err(CoreError::new(code, format!("{}: {why}", binding.bot)));
        match self
            .assess(
                engine,
                self.kind_of(binding),
                &terminal.expect_process,
                &found,
            )
            .await
        {
            StatusReason::Ready => {}
            StatusReason::NotRunning => {
                return refuse(ErrorCode::BotNotRunning, "the agent is not running");
            }
            StatusReason::Blocked => return refuse(ErrorCode::BotBlocked, "waiting at a question"),
            StatusReason::Working => return refuse(ErrorCode::BotWorking, "still working"),
            _ => return refuse(ErrorCode::BotNotReady, "not ready for a message"),
        }
        let (outcome, detail) = match engine.submit(&found.session, &typed).await {
            Ok(()) => (SendOutcome::Delivered, None),
            // Never sent again from here: the text may already be there (PRN-5).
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

    async fn reason(&self, binding: &Binding) -> StatusReason {
        let Ok((terminal, engine)) = self.terminal(binding) else {
            return StatusReason::Unavailable;
        };
        match engine.find(&terminal.label).await.as_deref() {
            // A server that is gone took its panes with it.
            Ok([]) | Err(EngineError::NoServer(_)) => StatusReason::Missing,
            Err(_) => StatusReason::Unavailable,
            Ok([found]) => {
                let kind = self.kind_of(binding);
                self.assess(engine, kind, &terminal.expect_process, found)
                    .await
            }
            Ok(_) => StatusReason::Ambiguous,
        }
    }

    async fn peek(
        &self,
        binding: &Binding,
        request: &ScreenRequest,
    ) -> Result<ScreenText, CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
        let found = self.pane(engine, &terminal.label).await?;
        engine
            .peek(&found.session, request)
            .await
            .map_err(engine_error)
    }

    fn control(&self) -> Option<&dyn TerminalControl> {
        Some(self)
    }
}

#[async_trait]
impl TerminalControl for TerminalAgent {
    async fn interrupt(&self, binding: &Binding) -> Result<(), CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
        let found = self.running_pane(engine, terminal).await?;
        let kind = self
            .kind_of(binding)
            .ok_or_else(|| unsupported("an interrupt of this kind of agent"))?;
        let reason = self
            .assess(engine, Some(kind), &terminal.expect_process, &found)
            .await;
        // The turn has ended. Grok quits on a second Ctrl+C at its composer.
        if reason == StatusReason::Ready {
            return Ok(());
        }
        engine
            .send_keys(&found.session, &[Input::Key(kind.interrupt_key())])
            .await
            .map_err(engine_error)
    }

    async fn resize(&self, binding: &Binding, size: PaneSize) -> Result<(), CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
        let found = self.running_pane(engine, terminal).await?;
        engine
            .resize(&found.session, size)
            .await
            .map_err(engine_error)
    }

    /// No check of the hint: keys are how a person answers a dialog (CORE-5).
    async fn send_keys(
        &self,
        binding: &Binding,
        keys: &[Input],
        _epoch: u32,
    ) -> Result<(), CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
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
        let found = self.running_pane(engine, terminal).await?;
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
