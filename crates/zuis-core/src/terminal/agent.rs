//! The agent provider for agents in a terminal, and the only caller of
//! [`TerminalEngine`]. Every write checks the pane first: text typed after an
//! agent has gone is run by the shell (PRN-2).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;

use async_trait::async_trait;
use tokio::time::{Instant, sleep};

use super::cmdline::quote;
use super::transcript::{cleared_from, first_prompt, parse_transcript, reported_ids, session_uuid};
use super::{
    BotLabel, ConfigDir, ConfigDirVar, EngineError, Found, KindSpec, KindTable, SessionRef,
    SessionSpec, StateHint, TerminalBinding, TerminalEngine, clean_text, command_line,
    only_a_shell,
};
use crate::Timestamp;
use crate::binding::{AgentBinding, Binding};
use crate::command::{PaneSize, ScreenRequest, ScreenText};
use crate::error::{CoreError, ErrorCode};
use crate::key::Input;
use crate::name::BotName;
use crate::profile::Profile;
use crate::provider::{
    AgentProvider, NewAgent, StartEnd, StartMode, Started, TerminalControl, unsupported,
};
use crate::status::{Delivery, SendOutcome, StatusReason};
use crate::transcript::{SessionSummary, Transcript, TranscriptStamp, Window};

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub poll: Duration,
    /// For a started agent to become ready or ask a question.
    pub start: Duration,
    /// For an agent asked to exit to be gone.
    pub exit: Duration,
    /// A start has failed if only a shell is there for this long.
    pub shell_grace: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(100),
            start: Duration::from_secs(30),
            exit: Duration::from_secs(20),
            shell_grace: Duration::from_secs(5),
        }
    }
}

/// The conversations an agent has saved, and the log its `SessionStart` hook
/// writes for zuis. Ids given to it are UUIDs.
pub trait SessionFiles: Send + Sync {
    fn exists(&self, config_dir: &Path, home: &Path, id: &str) -> bool;
    /// The whole transcript.
    fn read(&self, _config_dir: &Path, _home: &Path, _id: &str) -> Option<String> {
        None
    }
    /// The size of a transcript and when it last changed.
    fn stamp(&self, _config_dir: &Path, _home: &Path, _id: &str) -> Option<(u64, SystemTime)> {
        None
    }
    /// The start of a transcript.
    fn head(&self, _config_dir: &Path, _home: &Path, _id: &str) -> Option<String> {
        None
    }
    /// The conversations saved for a home, and when each was last written.
    fn list(&self, _config_dir: &Path, _home: &Path) -> Vec<(String, Timestamp)> {
        Vec::new()
    }
    /// Where the hook of a bot's agent appends what it is told.
    fn log_path(&self, _label: &str) -> Option<PathBuf> {
        None
    }
    /// Empties the log before an agent is started.
    fn clear_log(&self, _label: &str) -> std::io::Result<()> {
        Ok(())
    }
    fn log(&self, _label: &str) -> Option<String> {
        None
    }
    fn remove_log(&self, _label: &str) {}
}

/// Settings that make Claude Code append what it tells a `SessionStart` hook to
/// `log`. Passed as JSON, so there is no settings file.
fn hook_settings(log: &str) -> String {
    let command = format!("{{ cat; echo; }} >> {}", quote(log));
    let hook = serde_json::json!({ "type": "command", "command": command });
    serde_json::json!({ "hooks": { "SessionStart": [{ "hooks": [hook] }] } }).to_string()
}

/// How many sessions a list holds, the newest first.
const MAX_SESSIONS: usize = 100;
const MAX_NAME: usize = 80;

/// What the machine of zuisd says about where agents keep things.
#[derive(Clone)]
pub struct Host {
    pub user_home: PathBuf,
    /// The config directory variable in zuisd's own environment.
    pub config_dir: Option<String>,
    pub sessions: Arc<dyn SessionFiles>,
}

struct NoSessions;

impl SessionFiles for NoSessions {
    fn exists(&self, _: &Path, _: &Path, _: &str) -> bool {
        false
    }
}

pub struct TerminalAgent {
    /// The first engine gets new bots.
    engines: Vec<Arc<dyn TerminalEngine>>,
    kinds: KindTable,
    timing: Timing,
    host: Host,
}

fn runs(found: &Found, process: &str) -> bool {
    found.foreground.iter().any(|p| p == process)
}

/// Screen lines kept with a failed start.
const FAILURE_LINES: u16 = 200;

/// For reading files that may be large.
async fn blocking<T: Send + 'static>(
    read: impl FnOnce() -> T + Send + 'static,
) -> Result<T, CoreError> {
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|e| CoreError::new(ErrorCode::Internal, e.to_string()))
}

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
                config_dir: None,
                sessions: Arc::new(NoSessions),
            },
        }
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
            .or(self.host.config_dir.as_ref())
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

    fn engine_agent(&self, terminal: &TerminalBinding) -> Option<&'static str> {
        self.kinds
            .by_process(&terminal.expect_process)
            .and_then(|k| k.engine_agent)
    }

    /// Ready needs the process, the engine's agent name and an idle hint. A
    /// hint alone can stay "idle" after the agent has exited.
    fn assess(&self, terminal: &TerminalBinding, found: &Found) -> StatusReason {
        if !runs(found, &terminal.expect_process) {
            return StatusReason::NotRunning;
        }
        let expected = self.engine_agent(terminal);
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

    fn launch(
        terminal: &TerminalBinding,
        profile: &Profile,
        kind: &KindSpec,
        mode: &StartMode,
    ) -> Result<(Vec<String>, Option<String>), CoreError> {
        let session = match mode {
            // zuis picks the id of every new conversation (PRN-4).
            StartMode::Fresh => kind
                .session
                .map(|flags| (flags.fresh, uuid::Uuid::new_v4().to_string())),
            StartMode::Resume(id) => {
                let flags = kind
                    .session
                    .ok_or_else(|| unsupported("resume for this kind"))?;
                Some((flags.resume, id.as_str().to_owned()))
            }
            StartMode::Continue => {
                let flags = kind
                    .session
                    .ok_or_else(|| unsupported("continue for this kind"))?;
                let id = terminal.agent_session.clone().ok_or_else(|| {
                    CoreError::new(ErrorCode::NoSession, "there is no session to continue")
                })?;
                Some((flags.resume, id))
            }
        };
        let mut argv = profile.argv.clone();
        let flags = [
            (kind.model_flag, &profile.model),
            (kind.permission_flag, &profile.permission_mode),
        ];
        for (flag, value) in flags {
            if let (Some(flag), Some(value)) = (flag, value) {
                argv.extend([flag.to_owned(), value.clone()]);
            }
        }
        if let Some((flag, id)) = &session {
            argv.extend([(*flag).to_owned(), id.clone()]);
        }
        Ok((argv, session.map(|(_, id)| id)))
    }

    fn kind_with_transcripts(&self, terminal: &TerminalBinding) -> Option<&KindSpec> {
        self.kinds
            .by_process(&terminal.expect_process)
            .filter(|kind| kind.settings_flag.is_some())
    }

    /// The newest conversation of this run that was saved. Claude Code writes a
    /// file only once something was said, and cannot resume one without it.
    fn resumable(
        &self,
        terminal: &TerminalBinding,
        config: Option<&Path>,
        home: &Path,
    ) -> Result<String, CoreError> {
        let told = reported_ids(
            &self
                .host
                .sessions
                .log(&terminal.label.0)
                .unwrap_or_default(),
        );
        let mut ids = told.into_iter().rev().chain(terminal.agent_session.clone());
        let saved = |id: &String| config.is_none_or(|dir| self.host.sessions.exists(dir, home, id));
        ids.find(saved).ok_or_else(|| {
            CoreError::new(
                ErrorCode::NoSession,
                "there is no saved session to continue",
            )
        })
    }

    /// Where `/clear` led from the stored conversation, by the files alone.
    fn cleared_to(&self, terminal: &TerminalBinding, home: &Path) -> Option<String> {
        let config = Path::new(&terminal.config_dir.as_ref()?.path);
        let mut current = terminal.agent_session.clone()?;
        let mut files = self.host.sessions.list(config, home);
        let since = files.iter().find(|(id, _)| *id == current)?.1;
        // Only what was written since can have come after it.
        files.retain(|(id, at)| *at >= since && session_uuid(id).is_some());
        files.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        let mut parents: Vec<(String, Vec<String>)> = files
            .into_iter()
            .filter(|(id, _)| *id != current)
            .map(|(id, _)| {
                let head = self.host.sessions.head(config, home, &id);
                (id, cleared_from(&head.unwrap_or_default()))
            })
            .collect();
        // Each file is taken once, so this ends.
        while let Some(next) = parents.iter().position(|(_, p)| p.contains(&current)) {
            current = parents.remove(next).0;
        }
        Some(current)
    }

    /// Never answers a question the agent asks (PRN-3).
    async fn wait_for_start(
        &self,
        engine: &Arc<dyn TerminalEngine>,
        label: &BotLabel,
        kind: &KindSpec,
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
                    if runs(found, kind.expect_process) {
                        seen = true;
                        if kind.engine_agent.is_none() {
                            return Ok(StartEnd::Running(StatusReason::Unknown));
                        }
                        if found.agent.as_deref() == kind.engine_agent {
                            match found.hint {
                                StateHint::Idle => {
                                    return Ok(StartEnd::Running(StatusReason::Ready));
                                }
                                StateHint::Blocked => {
                                    return Ok(StartEnd::Running(StatusReason::Blocked));
                                }
                                StateHint::Working | StateHint::Unknown => {}
                            }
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
        terminal: &TerminalBinding,
        found: &Found,
    ) {
        // Only when it surely reads input: text typed at a question picks an
        // answer.
        if !matches!(
            self.assess(terminal, found),
            StatusReason::Ready | StatusReason::Working
        ) {
            return;
        }
        let Some(text) = self
            .kinds
            .by_process(&terminal.expect_process)
            .and_then(|k| k.exit_text)
        else {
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
    fn agent_kind(&self) -> &'static str {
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
                expect_process: kind.expect_process.to_owned(),
                agent_session: None,
                config_dir: None,
            }),
            instruction_file: kind.instruction_file.to_owned(),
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
            .kinds
            .get(&profile.kind.0)
            .filter(|k| k.expect_process == terminal.expect_process)
            .ok_or_else(|| {
                CoreError::new(
                    ErrorCode::ProfileUnknownKind,
                    format!("profile {} no longer fits this bot", profile.name),
                )
            })?;
        // A conversation stays where it was written.
        let config = kind.config_dir.map(|var| {
            let config = match (&mode, &terminal.config_dir) {
                (StartMode::Fresh, _) | (_, None) => self.config_dir(profile, var, &binding.home),
                (_, Some(stored)) => stored.clone(),
            };
            (var, config)
        });
        let mut terminal = terminal.clone();
        if mode == StartMode::Continue && kind.session.is_some() {
            let dir = config.as_ref().map(|(_, c)| Path::new(&c.path));
            terminal.agent_session = Some(self.resumable(&terminal, dir, &binding.home)?);
        }
        let (mut argv, agent_session) = Self::launch(&terminal, profile, kind, &mode)?;
        // CORE-6.
        if let Some(flag) = kind.settings_flag
            && let Some(log) = self.host.sessions.log_path(&terminal.label.0)
            && let Some(log) = log.to_str()
        {
            argv.extend([flag.to_owned(), hook_settings(log)]);
        }
        let mut env = profile.env.clone();
        env.retain(|(key, _)| !kind.fixed_env.iter().any(|(fixed, _)| key == fixed));
        env.extend(
            kind.fixed_env
                .iter()
                .map(|&(k, v)| (k.to_owned(), v.to_owned())),
        );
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
        if let StartMode::Resume(id) = &mode {
            let found = config.as_ref().is_some_and(|c| {
                self.host
                    .sessions
                    .exists(Path::new(&c.path), &binding.home, id.as_str())
            });
            if !found {
                return Err(CoreError::new(
                    ErrorCode::SessionNotFound,
                    format!("{} has no session {}", binding.bot, id.as_str()),
                ));
            }
        }
        command_line(&env, &argv)?;

        engine.ensure_running().await.map_err(engine_error)?;
        let panes = engine.find(&terminal.label).await.map_err(engine_error)?;
        match panes.as_slice() {
            [] => {}
            [pane] if runs(pane, kind.expect_process) => {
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
        self.host
            .sessions
            .clear_log(&terminal.label.0)
            .map_err(|e| {
                CoreError::new(
                    ErrorCode::Internal,
                    format!("cannot make the hook log: {e}"),
                )
            })?;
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
            [pane] => self.ask_to_exit(engine, terminal, pane).await,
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

    fn follow(&self, binding: &Binding) -> Option<AgentBinding> {
        let (terminal, _) = self.terminal(binding).ok()?;
        self.kind_with_transcripts(terminal)?;
        let told = reported_ids(
            &self
                .host
                .sessions
                .log(&terminal.label.0)
                .unwrap_or_default(),
        );
        let session = match told.last() {
            Some(last) => last.clone(),
            // No hook has spoken: follow what Claude Code notes about `/clear`.
            None => self.cleared_to(terminal, &binding.home)?,
        };
        (terminal.agent_session.as_ref() != Some(&session)).then(|| {
            AgentBinding::Terminal(TerminalBinding {
                agent_session: Some(session),
                ..terminal.clone()
            })
        })
    }

    fn last_write(&self, binding: &Binding) -> Option<Timestamp> {
        let (terminal, _) = self.terminal(binding).ok()?;
        self.kind_with_transcripts(terminal)?;
        let config = Path::new(&terminal.config_dir.as_ref()?.path);
        let id = terminal.agent_session.as_ref()?;
        let (_, at) = self.host.sessions.stamp(config, &binding.home, id)?;
        Some(at.into())
    }

    fn forget(&self, binding: &Binding) {
        let AgentBinding::Terminal(terminal) = &binding.agent;
        self.host.sessions.remove_log(&terminal.label.0);
    }

    async fn transcript(&self, binding: &Binding, window: Window) -> Result<Transcript, CoreError> {
        let (terminal, _) = self.terminal(binding)?;
        self.kind_with_transcripts(terminal)
            .ok_or_else(|| unsupported("a transcript of this kind of agent"))?;
        let session_id = terminal.agent_session.clone();
        let (Some(config), Some(id)) = (&terminal.config_dir, session_id.clone()) else {
            return Ok(Transcript {
                session_id,
                ..Transcript::default()
            });
        };
        let (sessions, config) = (self.host.sessions.clone(), PathBuf::from(&config.path));
        let home = binding.home.clone();
        blocking(move || {
            let raw = sessions.read(&config, &home, &id).unwrap_or_default();
            let mut transcript = parse_transcript(&raw).window(window);
            transcript.session_id = session_id;
            transcript
        })
        .await
    }

    async fn transcript_stamp(&self, binding: &Binding) -> Result<TranscriptStamp, CoreError> {
        let (terminal, _) = self.terminal(binding)?;
        if self.kind_with_transcripts(terminal).is_none() {
            return Ok(TranscriptStamp::default());
        }
        let session_id = terminal.agent_session.clone();
        let file = match (&terminal.config_dir, &session_id) {
            (Some(config), Some(id)) => {
                self.host
                    .sessions
                    .stamp(Path::new(&config.path), &binding.home, id)
            }
            _ => None,
        };
        Ok(TranscriptStamp { session_id, file })
    }

    async fn sessions(&self, binding: &Binding) -> Result<Vec<SessionSummary>, CoreError> {
        let (terminal, _) = self.terminal(binding)?;
        self.kind_with_transcripts(terminal)
            .ok_or_else(|| unsupported("the sessions of this kind of agent"))?;
        let Some(config) = &terminal.config_dir else {
            return Ok(Vec::new());
        };
        let (sessions, config) = (self.host.sessions.clone(), PathBuf::from(&config.path));
        let (home, active) = (binding.home.clone(), terminal.agent_session.clone());
        blocking(move || {
            let mut found = sessions.list(&config, &home);
            found.retain(|(id, _)| session_uuid(id).is_some());
            found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            found.truncate(MAX_SESSIONS);
            found
                .into_iter()
                .map(|(id, last_activity)| {
                    let head = sessions.head(&config, &home, &id).unwrap_or_default();
                    let name = first_prompt(&head).unwrap_or_default();
                    let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
                    SessionSummary {
                        is_active: active.as_ref() == Some(&id),
                        name: line.chars().take(MAX_NAME).collect(),
                        id,
                        last_activity,
                    }
                })
                .collect()
        })
        .await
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

    async fn send(&self, binding: &Binding, text: &str) -> Result<Delivery, CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
        self.check_message(text)?;
        let cleaned = clean_text(text);
        let found = self.pane(engine, &terminal.label).await?;
        let refuse = |code, why: &str| Err(CoreError::new(code, format!("{}: {why}", binding.bot)));
        match self.assess(terminal, &found) {
            StatusReason::Ready => {}
            StatusReason::NotRunning => {
                return refuse(ErrorCode::BotNotRunning, "the agent is not running");
            }
            StatusReason::Blocked => return refuse(ErrorCode::BotBlocked, "waiting at a question"),
            StatusReason::Working => return refuse(ErrorCode::BotWorking, "still working"),
            _ => return refuse(ErrorCode::BotNotReady, "not ready for a message"),
        }
        let (outcome, detail) = match engine.submit(&found.session, &cleaned.text).await {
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
            Ok([found]) => self.assess(terminal, found),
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
        let kind = self.kinds.by_process(&terminal.expect_process);
        if let Some(kind) = kind
            && keys
                .iter()
                .any(|k| matches!(k, Input::Key(k) if kind.refused_keys.contains(k)))
        {
            return Err(CoreError::new(
                ErrorCode::KeyNotAllowed,
                format!("Ctrl+Z would suspend {}; nothing was typed", kind.kind),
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
