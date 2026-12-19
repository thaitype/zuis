//! How the core drives an agent, whatever it runs in.

use async_trait::async_trait;

use crate::binding::{AgentBinding, Binding};
use crate::error::{CoreError, ErrorCode};
use crate::key::Key;
use crate::name::BotName;
use crate::profile::Profile;
use crate::status::{Delivery, StatusReason};

/// What a provider sets up for a new bot.
#[derive(Debug, Clone)]
pub struct NewAgent {
    pub agent: AgentBinding,
    /// The file in the home that tells the agent who it is.
    pub instruction_file: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMode {
    Fresh,
    /// Resume the conversation zuis started for this bot.
    Continue,
}

/// How a start ended once the agent was launched.
#[derive(Debug, Clone)]
pub enum StartEnd {
    Running(StatusReason),
    /// Not ready in time, with the last screen. The agent may still come up.
    TimedOut(String),
}

#[derive(Debug, Clone)]
pub struct Started {
    /// The binding to store from now on.
    pub agent: AgentBinding,
    pub end: StartEnd,
}

#[async_trait]
pub trait AgentProvider: Send + Sync {
    /// Matches [`AgentBinding::kind`] of the bots it drives.
    fn agent_kind(&self) -> &'static str;
    /// `None` if this provider does not run the profile's kind.
    fn bind(&self, bot: &BotName, profile: &Profile) -> Option<NewAgent>;
    /// An error means nothing about the bot's record should change.
    async fn start(
        &self,
        binding: &Binding,
        profile: &Profile,
        mode: StartMode,
    ) -> Result<Started, CoreError>;
    /// Returns a note if the bot is stopped but something was left behind.
    async fn stop(&self, binding: &Binding) -> Result<Option<String>, CoreError>;
    async fn send(&self, binding: &Binding, text: &str) -> Result<Delivery, CoreError>;
    async fn reason(&self, binding: &Binding) -> StatusReason;
    async fn peek(&self, binding: &Binding, lines: u16) -> Result<String, CoreError>;

    /// Key control, for providers that have it.
    fn control(&self) -> Option<&dyn TerminalControl> {
        None
    }
}

/// Keys are separate from messages: they are how a person answers a dialog.
#[async_trait]
pub trait TerminalControl: Send + Sync {
    /// The core has already checked the epoch and holds the bot's lock.
    async fn send_keys(&self, binding: &Binding, keys: &[Key], epoch: u32)
    -> Result<(), CoreError>;
}

pub(crate) fn unsupported(what: &str) -> CoreError {
    CoreError::new(ErrorCode::Unsupported, format!("{what} is not supported"))
}
