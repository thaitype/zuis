//! What crosses, as plain data. `convert` turns each into the type of
//! `zuis-core` it stands for.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::key::WireInput;

/// The terminal engines that can be named on the wire. A closed list, so that
/// an `EngineKind` can be made on the node without leaking a string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKindName {
    Herdr,
    /// For tests.
    Fake,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireHint {
    Idle,
    Working,
    Blocked,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireFound {
    pub session: String,
    pub foreground: Vec<String>,
    pub agent: Option<String>,
    pub hint: WireHint,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSpec {
    pub label: String,
    pub cwd: String,
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub env_from_file: Vec<(String, String)>,
    pub argv: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSize {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireScreenRequest {
    pub lines: u16,
    pub visible: bool,
    pub ansi: bool,
    pub size: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireScreen {
    pub text: String,
    pub size: Option<WireSize>,
}

/// A moment, as whole seconds and nanoseconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireTime {
    pub secs: u64,
    pub nanos: u32,
}

impl From<SystemTime> for WireTime {
    fn from(time: SystemTime) -> Self {
        let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
        Self {
            secs: since.as_secs(),
            nanos: since.subsec_nanos(),
        }
    }
}

impl From<WireTime> for SystemTime {
    fn from(time: WireTime) -> Self {
        UNIX_EPOCH + std::time::Duration::new(time.secs, time.nanos)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireFileType {
    File,
    Folder,
    Link,
    Other,
}

/// What an lstat says. The field `kind` is the file's own: it sits in a body,
/// so it never meets the frame's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireStat {
    pub size: u64,
    pub modified: WireTime,
    pub kind: WireFileType,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireEntry {
    pub name: String,
    pub stat: WireStat,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireWindow {
    pub limit: Option<usize>,
    pub offset: usize,
    pub since: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireRole {
    Human,
    Agent,
    Event,
    CompactSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireTool {
    pub id: String,
    pub name: String,
    pub input: Value,
    pub is_task: bool,
    pub result: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_creation_input_tokens: Option<u64>,
    pub cache_read_input_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireTurn {
    pub role: WireRole,
    pub timestamp: Option<String>,
    pub text: Option<String>,
    pub thinking: Option<String>,
    pub tools: Vec<WireTool>,
    pub usage: Option<WireUsage>,
    pub mid_work: bool,
    pub origin: Option<String>,
    /// The kind of an event: a field of the turn, in a body.
    pub kind: Option<String>,
    pub tool_use_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireTranscript {
    pub session_id: Option<String>,
    pub turns: Vec<WireTurn>,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSession {
    pub id: String,
    pub name: String,
    /// RFC 3339.
    pub last_activity: String,
    pub is_active: bool,
}

/// Where an agent keeps what it saves about one bot. The runner reads its own
/// hook log, so no log text crosses; the path of the log does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireWhere {
    /// The agent kind whose reader runs: `claude` or `grok`.
    pub agent: String,
    pub home: String,
    pub config_dir: Option<String>,
    pub hook_log: Option<String>,
}

/// A request that sends keys.
pub type WireKeys = Vec<WireInput>;
