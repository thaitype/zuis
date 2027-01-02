//! The queue a message waits in until its bot is ready (@ref CORE-14). The core
//! knows no database: whoever builds it gives a [`SendQueue`].

use async_trait::async_trait;

use crate::error::CoreError;
use crate::name::BotName;
use crate::status::{StatusReason, WaitingFor};

/// How a message goes to its bot (@ref CORE-14).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Queue,
    Steer,
    Now,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Steer => "steer",
            Self::Now => "now",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        [Self::Queue, Self::Steer, Self::Now]
            .into_iter()
            .find(|mode| mode.as_str() == word)
    }
}

/// A message to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMessage {
    pub bot: BotName,
    /// After cleaning, without the sender tag.
    pub text: String,
    /// The way the sender came in by, as in the audit log (@ref SERVER-5).
    pub via: String,
    pub actor: Option<String>,
    pub from_bot: Option<String>,
    pub mode: Mode,
}

/// A message in the queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    pub id: i64,
    pub text: String,
    pub from_bot: Option<String>,
    /// The way the sender came in by, and who it is (@ref SERVER-6).
    pub via: String,
    pub actor: Option<String>,
    pub mode: Mode,
    /// UTC, RFC 3339 with nine decimals, as in the send log.
    pub queued_at: String,
    /// Whether it is being typed.
    pub sending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Added {
    pub id: i64,
    /// 1 is next.
    pub position: i64,
}

/// Where a message stands that was not typed at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: i64,
    pub position: i64,
    /// What the bot was when the message was queued.
    pub reason: StatusReason,
    pub waiting_for: Option<WaitingFor>,
}

/// What became of a message that was being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Delivered,
    Uncertain,
    /// With the error code.
    Failed(String),
}

/// Why a waiting message was never typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelReason {
    Deleted,
    BotStopped,
    BotRemoved,
}

/// A message leaves the queue and gets its row in the send log in one step.
#[async_trait]
pub trait SendQueue: Send + Sync {
    /// Adds a message at the place its mode has.
    async fn add(&self, message: &NewMessage) -> Result<Added, CoreError>;
    /// The one being typed first, then the waiting ones, the next one first.
    async fn list(&self, bot: &BotName) -> Result<Vec<Queued>, CoreError>;
    /// The ids of `list` and whether each is being typed, without the texts.
    async fn places(&self, bot: &BotName) -> Result<Vec<(i64, bool)>, CoreError>;
    /// The bots that have a message in the queue.
    async fn bots(&self) -> Result<Vec<BotName>, CoreError>;
    /// The head becomes `sending` and is returned. `None` when nothing waits or
    /// one is being typed already.
    async fn take(&self, bot: &BotName) -> Result<Option<Queued>, CoreError>;
    /// A message that was being typed waits again, where it was.
    async fn put_back(&self, id: i64) -> Result<(), CoreError>;
    /// A message that was being typed leaves with its outcome.
    async fn finish(&self, id: i64, outcome: Outcome) -> Result<(), CoreError>;
    /// Cancels one waiting message, as deleted. `false` if it does not wait.
    async fn delete(&self, bot: &BotName, id: i64) -> Result<bool, CoreError>;
    /// Puts a waiting message before another, or at the end. `false` if either
    /// of them does not wait.
    async fn move_before(
        &self,
        bot: &BotName,
        id: i64,
        before: Option<i64>,
    ) -> Result<bool, CoreError>;
    /// Cancels every waiting message of a bot and returns how many.
    async fn cancel_all(&self, bot: &BotName, reason: CancelReason) -> Result<usize, CoreError>;
    /// For a start of the process: what was being typed is uncertain.
    async fn recover(&self) -> Result<usize, CoreError>;
}
