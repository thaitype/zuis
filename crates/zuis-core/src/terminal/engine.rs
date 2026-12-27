//! What a terminal program such as Herdr has to offer (@ref CORE-9).

use std::path::PathBuf;

use async_trait::async_trait;

use super::{BotLabel, EngineKind};
use crate::command::{PaneSize, ScreenRequest, ScreenText};
use crate::key::Input;

/// A pane, as the engine names it. Good for one request only; never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRef(pub String);

/// The engine's own view of the agent. It can be stale, so it is never enough
/// on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateHint {
    Idle,
    Working,
    Blocked,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub session: SessionRef,
    /// Names of the foreground processes.
    pub foreground: Vec<String>,
    /// The agent the engine detects in the pane, if it can.
    pub agent: Option<String>,
    pub hint: StateHint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSpec {
    pub label: BotLabel,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// Variables whose value is read from a file by the shell right before the agent starts
    /// (variable, absolute path), so that a credential is never in the typed line.
    pub env_from_file: Vec<(String, String)>,
    pub argv: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineInfo {
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    /// The engine could not be reached. Nothing was sent.
    #[error("engine unavailable: {0}")]
    Unavailable(String),
    /// Nothing is listening: there is no server, so no pane and no agent
    /// either. Nothing was sent.
    #[error("engine unavailable: {0}")]
    NoServer(String),
    #[error("pane not found")]
    NotFound,
    #[error("engine refused ({code}): {message}")]
    Rejected { code: String, message: String },
    /// No answer in time. The request may have been carried out.
    #[error("engine did not answer in time")]
    Timeout,
    /// The connection broke after the request was written.
    #[error("connection to the engine lost")]
    Lost,
}

/// Whether a pane's foreground is nothing but a shell, so that typed text is
/// read as a command.
pub fn only_a_shell(foreground: &[String]) -> bool {
    const SHELLS: [&str; 6] = ["bash", "sh", "zsh", "fish", "dash", "ksh"];
    !foreground.is_empty() && foreground.iter().all(|p| SHELLS.contains(&p.as_str()))
}

#[async_trait]
pub trait TerminalEngine: Send + Sync {
    fn kind(&self) -> EngineKind;
    async fn check(&self) -> Result<EngineInfo, EngineError>;
    /// Starts the engine if it is not there and may be started. Called before
    /// an agent is started, and at no other time.
    async fn ensure_running(&self) -> Result<(), EngineError> {
        self.check().await.map(drop)
    }
    /// Every pane that carries this label.
    async fn find(&self, label: &BotLabel) -> Result<Vec<Found>, EngineError>;
    /// Runs the command in the labelled pane if only a shell is there,
    /// otherwise in a new pane with that label. Before typing, the engine
    /// checks again that the foreground is a shell.
    async fn start_session(&self, spec: &SessionSpec) -> Result<Found, EngineError>;
    async fn stop_session(&self, session: &SessionRef) -> Result<(), EngineError>;
    /// Gives `text` to the program as one input, then presses Enter.
    async fn submit(&self, session: &SessionRef, text: &str) -> Result<(), EngineError>;
    async fn send_keys(&self, session: &SessionRef, keys: &[Input]) -> Result<(), EngineError>;
    /// Gives the pane this many columns and rows. `peek` says them afterwards.
    async fn resize(&self, session: &SessionRef, size: PaneSize) -> Result<(), EngineError>;
    async fn peek(
        &self,
        session: &SessionRef,
        request: &ScreenRequest,
    ) -> Result<ScreenText, EngineError>;
}

/// An engine that cannot be reached: every call is `Unavailable`. What a
/// runtime has before its runner has joined.
#[derive(Debug, Clone)]
pub struct NoEngine(pub String);

#[async_trait]
impl TerminalEngine for NoEngine {
    fn kind(&self) -> EngineKind {
        EngineKind("herdr")
    }
    async fn check(&self) -> Result<EngineInfo, EngineError> {
        Err(EngineError::Unavailable(self.0.clone()))
    }
    async fn find(&self, _: &BotLabel) -> Result<Vec<Found>, EngineError> {
        Err(EngineError::Unavailable(self.0.clone()))
    }
    async fn start_session(&self, _: &SessionSpec) -> Result<Found, EngineError> {
        Err(EngineError::Unavailable(self.0.clone()))
    }
    async fn stop_session(&self, _: &SessionRef) -> Result<(), EngineError> {
        Err(EngineError::Unavailable(self.0.clone()))
    }
    async fn submit(&self, _: &SessionRef, _: &str) -> Result<(), EngineError> {
        Err(EngineError::Unavailable(self.0.clone()))
    }
    async fn send_keys(&self, _: &SessionRef, _: &[Input]) -> Result<(), EngineError> {
        Err(EngineError::Unavailable(self.0.clone()))
    }
    async fn resize(&self, _: &SessionRef, _: PaneSize) -> Result<(), EngineError> {
        Err(EngineError::Unavailable(self.0.clone()))
    }
    async fn peek(&self, _: &SessionRef, _: &ScreenRequest) -> Result<ScreenText, EngineError> {
        Err(EngineError::Unavailable(self.0.clone()))
    }
}
