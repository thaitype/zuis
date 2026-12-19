//! What a bot and the people talking to it have said, as zuis shows it (API-1).

use serde_json::Value;
use std::time::SystemTime;

use crate::Timestamp;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transcript {
    /// The conversation it was read from.
    pub session_id: Option<String>,
    /// In the order of the conversation. A window of it, if one was asked for.
    pub turns: Vec<Turn>,
    /// How many turns there are in all.
    pub total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnRole {
    Human,
    Agent,
    /// Something that happened, such as a background task that finished.
    Event,
    /// What the agent kept of the conversation when it shortened it.
    CompactSummary,
}

impl TurnRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
            Self::Event => "event",
            Self::CompactSummary => "compact_summary",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub role: TurnRole,
    /// As the agent wrote it.
    pub timestamp: Option<String>,
    pub text: Option<String>,
    pub thinking: Option<String>,
    pub tools: Vec<ToolCall>,
    pub usage: Option<Usage>,
    /// A message sent while the agent was working.
    pub mid_work: bool,
    /// Who the record says sent such a message.
    pub origin: Option<String>,
    /// What an event is.
    pub kind: Option<String>,
    /// On an event: the tool call that started the task.
    pub tool_use_id: Option<String>,
}

impl Turn {
    pub(crate) fn new(role: TurnRole, timestamp: Option<String>, text: Option<String>) -> Self {
        Self {
            role,
            timestamp,
            text,
            thinking: None,
            tools: Vec::new(),
            usage: None,
            mid_work: false,
            origin: None,
            kind: None,
            tool_use_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
    /// Starts a subagent.
    pub is_task: bool,
    pub result: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_creation_input_tokens: Option<u64>,
    pub cache_read_input_tokens: Option<u64>,
}

/// Enough of a bot's transcript to see that it changed, without reading it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TranscriptStamp {
    pub session_id: Option<String>,
    /// Size and time of change, when the conversation has been saved.
    pub file: Option<(u64, SystemTime)>,
}

/// Which turns to return. Without any, all of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Window {
    /// At most this many, counted from the end.
    pub limit: Option<usize>,
    /// Leaving out this many of the newest.
    pub offset: usize,
    /// All turns from this index on. Wins over the other two, unless it is past
    /// the end.
    pub since: Option<usize>,
}

impl Transcript {
    /// Sets `total` and keeps the turns of the window.
    pub fn window(mut self, window: Window) -> Self {
        let total = self.turns.len();
        self.total = total;
        if let Some(since) = window.since.filter(|since| *since <= total) {
            self.turns.drain(..since);
        } else if let Some(limit) = window.limit {
            let end = total.saturating_sub(window.offset);
            self.turns.truncate(end);
            self.turns.drain(..end.saturating_sub(limit));
        }
        self
    }
}

/// A conversation that was saved for a bot's home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: String,
    /// The first thing a person said in it, cut short. Empty if nothing.
    pub name: String,
    pub last_activity: Timestamp,
    /// The one `continue` resumes.
    pub is_active: bool,
}
