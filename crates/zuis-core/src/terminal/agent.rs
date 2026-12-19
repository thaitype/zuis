//! The agent provider for agents in a terminal, and the only caller of
//! [`TerminalEngine`]. Every write checks the pane first: text typed after an
//! agent has gone is run by the shell.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::{Instant, sleep};

use super::{
    BotLabel, EngineError, Found, KindSpec, KindTable, SessionRef, SessionSpec, StateHint,
    TerminalBinding, TerminalEngine, clean_text, command_line,
};
use crate::binding::{AgentBinding, Binding};
use crate::error::{CoreError, ErrorCode};
use crate::key::Key;
use crate::name::BotName;
use crate::profile::Profile;
use crate::provider::{
    AgentProvider, NewAgent, StartEnd, StartMode, Started, TerminalControl, unsupported,
};
use crate::status::{BotStatus, Delivery, SendOutcome};

/// How long to wait for things to happen in a pane.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Between two looks at the pane.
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

pub struct TerminalAgent {
    /// The first engine gets new bots.
    engines: Vec<Arc<dyn TerminalEngine>>,
    kinds: KindTable,
    timing: Timing,
}

fn runs(found: &Found, process: &str) -> bool {
    found.foreground.iter().any(|p| p == process)
}

const SHELLS: [&str; 6] = ["bash", "sh", "zsh", "fish", "dash", "ksh"];
/// Screen lines kept with a failed start.
const FAILURE_LINES: u16 = 200;

fn only_a_shell(found: &Found) -> bool {
    !found.foreground.is_empty()
        && found
            .foreground
            .iter()
            .all(|p| SHELLS.contains(&p.as_str()))
}

fn engine_error(error: EngineError) -> CoreError {
    let code = match error {
        EngineError::Unavailable(_) | EngineError::Timeout | EngineError::Lost => {
            ErrorCode::EngineUnavailable
        }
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

    /// The one pane with the bot's label.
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

    /// The agent name the engine must report for this bot, from its kind.
    fn engine_agent(&self, terminal: &TerminalBinding) -> Option<&'static str> {
        self.kinds
            .by_process(&terminal.expect_process)
            .and_then(|k| k.engine_agent)
    }

    /// Ready needs the process, the engine's agent name and an idle hint. A
    /// hint alone can stay "idle" after the agent has exited.
    fn assess(&self, terminal: &TerminalBinding, found: &Found) -> BotStatus {
        if !runs(found, &terminal.expect_process) {
            return BotStatus::NotRunning;
        }
        let expected = self.engine_agent(terminal);
        if expected.is_none() || found.agent.as_deref() != expected {
            return BotStatus::Unknown;
        }
        match found.hint {
            StateHint::Idle => BotStatus::Ready,
            StateHint::Working => BotStatus::Working,
            StateHint::Blocked => BotStatus::Blocked,
            StateHint::Unknown => BotStatus::Unknown,
        }
    }

    /// The command of a start, with the session it belongs to.
    fn launch(
        terminal: &TerminalBinding,
        profile: &Profile,
        kind: &KindSpec,
        mode: StartMode,
    ) -> Result<(Vec<String>, Option<String>), CoreError> {
        let session = match mode {
            // zuis picks the id, so it only ever resumes its own.
            StartMode::Fresh => kind
                .session
                .map(|flags| (flags.fresh, uuid::Uuid::new_v4().to_string())),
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

    /// Looks at the pane until the agent is ready, asks a question, goes away
    /// or the time is up. It never answers the question.
    async fn wait_for_start(
        &self,
        engine: &Arc<dyn TerminalEngine>,
        label: &BotLabel,
        kind: &KindSpec,
        mode: StartMode,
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
                            return Ok(StartEnd::Running(BotStatus::Unknown));
                        }
                        if found.agent.as_deref() == kind.engine_agent {
                            match found.hint {
                                StateHint::Idle => {
                                    return Ok(StartEnd::Running(BotStatus::Ready));
                                }
                                StateHint::Blocked => {
                                    return Ok(StartEnd::Running(BotStatus::Blocked));
                                }
                                StateHint::Working | StateHint::Unknown => {}
                            }
                        }
                    } else {
                        // Right after typing, the shell is still there.
                        gone = seen
                            || (only_a_shell(found) && began.elapsed() >= self.timing.shell_grace);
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
                    .peek(&session, FAILURE_LINES)
                    .await
                    .unwrap_or_default();
                if !gone {
                    return Ok(StartEnd::TimedOut(screen));
                }
                let code = match mode {
                    StartMode::Fresh => ErrorCode::StartFailed,
                    StartMode::Continue => ErrorCode::ContinueFailed,
                };
                return Err(
                    CoreError::new(code, "the agent exited while starting").with_detail(screen)
                );
            }
        }
    }

    /// Asks the agent to exit and waits for it, within the time limit.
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
            BotStatus::Ready | BotStatus::Working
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

    /// The pane, if the agent is still in it.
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
        let (argv, agent_session) = Self::launch(terminal, profile, kind, mode)?;
        command_line(&profile.env, &argv)?;

        let panes = engine.find(&terminal.label).await.map_err(engine_error)?;
        match panes.as_slice() {
            [] => {}
            [pane] if runs(pane, kind.expect_process) => {
                return Err(CoreError::new(
                    ErrorCode::BotRunning,
                    format!("{} is running", binding.bot),
                ));
            }
            [pane] if only_a_shell(pane) => {}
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
            env: profile.env.clone(),
            argv,
        };
        let pane = engine.start_session(&spec).await.map_err(engine_error)?;
        let end = self
            .wait_for_start(engine, &terminal.label, kind, mode, pane.session)
            .await?;
        Ok(Started {
            agent: AgentBinding::Terminal(TerminalBinding {
                agent_session,
                ..terminal.clone()
            }),
            end,
        })
    }

    async fn stop(&self, binding: &Binding) -> Result<Option<String>, CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
        let panes = engine.find(&terminal.label).await.map_err(engine_error)?;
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
            Ok(()) | Err(EngineError::NotFound) => None,
            Err(e) => Some(format!("the pane could not be closed: {e}")),
        })
    }

    async fn send(&self, binding: &Binding, text: &str) -> Result<Delivery, CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
        let cleaned = clean_text(text);
        if cleaned.text.is_empty() {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                "nothing left after removing control characters",
            ));
        }
        let found = self.pane(engine, &terminal.label).await?;
        let refuse = |code, why: &str| Err(CoreError::new(code, format!("{}: {why}", binding.bot)));
        match self.assess(terminal, &found) {
            BotStatus::Ready => {}
            BotStatus::NotRunning => {
                return refuse(ErrorCode::BotNotRunning, "the agent is not running");
            }
            BotStatus::Blocked => return refuse(ErrorCode::BotBlocked, "waiting at a question"),
            BotStatus::Working => return refuse(ErrorCode::BotWorking, "still working"),
            _ => return refuse(ErrorCode::BotNotReady, "not ready for a message"),
        }
        let (outcome, detail) = match engine.submit(&found.session, &cleaned.text).await {
            Ok(()) => (SendOutcome::Delivered, None),
            // Never sent again from here: the text may already be there.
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

    async fn status(&self, binding: &Binding) -> BotStatus {
        let Ok((terminal, engine)) = self.terminal(binding) else {
            return BotStatus::Unavailable;
        };
        match engine.find(&terminal.label).await.as_deref() {
            Err(_) => BotStatus::Unavailable,
            Ok([]) => BotStatus::Missing,
            Ok([found]) => self.assess(terminal, found),
            Ok(_) => BotStatus::Ambiguous,
        }
    }

    async fn peek(&self, binding: &Binding, lines: u16) -> Result<String, CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
        let found = self.pane(engine, &terminal.label).await?;
        engine
            .peek(&found.session, lines)
            .await
            .map_err(engine_error)
    }

    fn control(&self) -> Option<&dyn TerminalControl> {
        Some(self)
    }
}

#[async_trait]
impl TerminalControl for TerminalAgent {
    /// No check of the hint: keys are how a person answers a dialog.
    async fn send_keys(
        &self,
        binding: &Binding,
        keys: &[Key],
        _epoch: u32,
    ) -> Result<(), CoreError> {
        let (terminal, engine) = self.terminal(binding)?;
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
