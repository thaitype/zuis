use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;

/// Text on the wire, with `unknown` for every value not listed here.
macro_rules! open_enum {
    ($(#[$doc:meta])* $type:ident { $($variant:ident => $wire:literal,)+ }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
        #[serde(rename_all = "snake_case")]
        #[non_exhaustive]
        pub enum $type {
            $($variant,)+
        }

        impl $type {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire,)+
                }
            }

            pub fn from_wire(value: &str) -> Self {
                match value {
                    $($wire => Self::$variant,)+
                    _ => Self::Unknown,
                }
            }
        }

        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer).map(|value| Self::from_wire(&value))
            }
        }
    };
}

open_enum! {
    /// `unknown` means the agent runs but its readiness cannot be told. Treat
    /// a value you do not know the same way.
    BotStatus {
        Created => "created",
        Stopped => "stopped",
        Ready => "ready",
        Working => "working",
        Blocked => "blocked",
        Unknown => "unknown",
        NotRunning => "not_running",
        Missing => "missing",
        Ambiguous => "ambiguous",
        Unavailable => "unavailable",
    }
}

open_enum! {
    /// `delivered` means written to the agent, not read by it. After
    /// `uncertain`, or a value you do not know, look before sending again.
    SendOutcome {
        Delivered => "delivered",
        Uncertain => "uncertain",
        Unknown => "unknown",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Health {
    pub version: String,
    pub engines: Vec<EngineHealth>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EngineHealth {
    pub kind: String,
    pub available: bool,
    pub engine_version: Option<String>,
}

/// A profile without its command, which can hold account paths.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProfileInfo {
    pub name: String,
    pub kind: String,
    pub description: Option<String>,
    pub model: Option<String>,
    pub builtin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProfileList {
    pub items: Vec<ProfileInfo>,
}

/// How the bot's agent is held. `kind` is `terminal` for now; other kinds may
/// come with other fields.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AgentInfo {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect_process: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BotInfo {
    pub name: String,
    pub profile: String,
    pub home: String,
    pub agent: AgentInfo,
    pub status: BotStatus,
    pub epoch: u32,
    /// RFC 3339.
    pub created_at: String,
    /// Set when stopping left something behind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BotList {
    pub items: Vec<BotInfo>,
    /// Pass as `after` to get the next page.
    pub next: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateBot {
    pub name: String,
    pub profile: String,
    /// An absolute path. The default is under the data directory of zuisd.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StartBot {
    /// Resume the conversation zuis started for this bot.
    #[serde(default, rename = "continue")]
    pub resume: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SendMessage {
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SendResult {
    pub bot: String,
    pub outcome: SendOutcome,
    /// Bytes written, after control characters were removed.
    pub bytes: usize,
    pub removed_chars: usize,
    pub at: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SendKeys {
    /// `Enter`, `Escape`, `Tab`, `Up`, `Down`, `Left`, `Right`, `Backspace`,
    /// `C-c`, `C-d` or one printable character.
    pub keys: Vec<String>,
    /// Refuse the keys if the bot has been started again since this epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epoch: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Screen {
    pub bot: String,
    pub text: String,
    pub epoch: u32,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub retry_safe: bool,
    /// Longer context, such as the screen of a failed start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ErrorEnvelope {
    pub error: ApiError,
}
