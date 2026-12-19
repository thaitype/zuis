//! The agent provider for agents in a terminal, and the only caller of
//! [`TerminalEngine`]. Every write checks the pane first: text typed after an
//! agent has gone is run by the shell.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use super::{
    BotLabel, EngineError, Found, KindTable, StateHint, TerminalBinding, TerminalEngine, clean_text,
};
use crate::binding::{AgentBinding, Binding};
use crate::error::{CoreError, ErrorCode};
use crate::key::Key;
use crate::name::BotName;
use crate::profile::Profile;
use crate::provider::{AgentProvider, NewAgent, TerminalControl};
use crate::status::{BotStatus, Delivery, SendOutcome};

/// How long to wait for things to happen in a pane.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Between two looks at the pane.
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(100),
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
