use serde::{Deserialize, Serialize};

/// Why a call failed, as a closed list that both sides know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// The runner has no bot of this name. The same in every group.
    UnknownBot,
    /// The protocol or the runner is not the one the node speaks.
    UnsupportedVersion,
    /// The message is not one this side takes: a body that does not fit its
    /// kind, or a request only the other side may make.
    BadRequest,
    /// Asked of the socket of a runner for the bot: neither a send nor an interrupt.
    Refused,
    EngineUnavailable,
    EngineNoServer,
    EngineNotFound,
    EngineRejected,
    EngineTimeout,
    EngineLost,
    FilesNotFound,
    FilesDenied,
    FilesTooLarge,
    FilesUnavailable,
    FilesIo,
    TranscriptUnreadable,
    Internal,
}

/// What a close for a version names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub protocol: u32,
    pub runner_version: String,
}

/// The `error` of an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: Code,
    pub message: String,
    /// The engine's own code, for `engine_rejected`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_code: Option<String>,
    /// For `files_too_large`: what was asked and the most allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<u64>,
    /// For `unsupported_version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted: Option<Wanted>,
}

impl ErrorBody {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            engine_code: None,
            asked: None,
            cap: None,
            wanted: None,
        }
    }

    pub fn unknown_bot(bot: &str) -> Self {
        Self::new(Code::UnknownBot, format!("no bot {bot} here"))
    }
}

impl std::fmt::Display for ErrorBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}
