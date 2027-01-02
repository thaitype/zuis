//! Everything about agents that live in a terminal.

mod agent;
mod cmdline;
mod engine;
mod kind;
mod profiles;
mod screen;
mod state;
mod text;
mod typing;

pub use agent::{Host, TerminalAgent, Timing, engine_error};
pub use cmdline::{command_line, quote};
pub use engine::{
    EngineError, EngineInfo, Found, NoEngine, SessionRef, SessionSpec, StateHint, TerminalEngine,
    only_a_shell,
};
pub use kind::{
    AgentKind, BuiltinProfile, ConfigDirVar, Conversation, HookLog, KindTable, Launch, LaunchInput,
    ProfileRules, RefusedKey, SessionQuery, SessionStore, Where, blocking, try_blocking,
};
pub use profiles::{ProfileError, builtin_profiles, resolve_profile};
pub use screen::{Row, Screen};
pub use text::{Cleaned, clean_text};

/// The name of a terminal engine, such as `herdr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineKind(pub &'static str);

/// The label zuisd puts on a bot's pane. Engines reuse pane ids, so the label
/// is how a bot is found again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotLabel(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalBinding {
    pub engine: EngineKind,
    pub label: BotLabel,
    /// The foreground process that proves the agent is there.
    pub expect_process: String,
    /// The conversation to continue: made by zuis, or named by the user (@ref PRN-4).
    pub agent_session: Option<String>,
    /// The config directory the last start gave the agent, which is where the
    /// conversation is.
    pub config_dir: Option<ConfigDir>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigDir {
    pub path: String,
    /// Whether the variable is set to `path`. If not, it is unset, which an
    /// agent does not treat the same as being set to its default.
    pub explicit: bool,
}
