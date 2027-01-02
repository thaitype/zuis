use std::path::PathBuf;

use crate::name::{BotName, ProfileName};
use crate::profile::KindName;
use crate::terminal::TerminalBinding;

/// What the user asked for last. The live state is [`crate::BotStatus`] (@ref CORE-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifecycle {
    Created,
    Started,
    Stopped,
}

/// The data one provider needs to find its bot again.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AgentBinding {
    Terminal(TerminalBinding),
}

impl AgentBinding {
    pub fn provider(&self) -> &'static str {
        match self {
            Self::Terminal(_) => "terminal",
        }
    }
}

/// One bot's record (@ref CORE-2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub bot: BotName,
    pub profile: ProfileName,
    pub home: PathBuf,
    /// The kind of agent the bot was made with.
    pub kind: KindName,
    pub agent: AgentBinding,
    /// Where the bot runs; set at create and never changed.
    pub runtime: crate::RuntimeName,
    /// The name of the container and volume of a runtime that has them.
    pub boxed: Option<String>,
    pub lifecycle: Lifecycle,
    /// What a send without a mode does while the bot is busy: as its profile
    /// said at the last start (@ref CORE-14).
    pub while_working: crate::profile::WhileWorking,
    /// Whether text typed while it works joins the turn, as read at the last
    /// start; `None` while that is not known.
    pub can_steer: Option<bool>,
    /// Whether the agent was seen running in this run.
    pub agent_seen: bool,
    /// When the last start began, after what the run before left waiting was
    /// cancelled: what is cancelled after it is of this run.
    pub started_at: Option<crate::Timestamp>,
    /// Goes up by one on every successful start.
    pub epoch: u32,
    pub created_at: crate::Timestamp,
    /// The last start, message or keys through zuis. What the agent wrote since
    /// is added when the bot is looked at.
    pub last_active_at: Option<crate::Timestamp>,
}
