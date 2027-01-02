//! The calls, one type for each kind, with the body of its request and the
//! body of its good answer. They are the bodies of @ref RUNNER-1.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::body::*;
use crate::frame::{Call, Kind};
use crate::key::WireInput;

macro_rules! call {
    ($name:ident, $kind:ident, $req:ty, $res:ty) => {
        #[derive(Debug, Clone, Copy)]
        pub struct $name;
        impl Call for $name {
            const KIND: Kind = Kind::$kind;
            type Request = $req;
            type Response = $res;
        }
    };
}

/// A body with nothing in it. It is an object, so that a request is never
/// mistaken for an answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

// term.*

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindReq {
    pub label: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindRes {
    pub found: Vec<WireFound>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRes {
    pub version: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartSessionReq {
    pub spec: WireSpec,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionReq {
    pub session: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmitReq {
    pub session: String,
    pub text: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendKeysReq {
    pub session: String,
    pub keys: Vec<WireInput>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResizeReq {
    pub session: String,
    pub size: WireSize,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeekReq {
    pub session: String,
    pub request: WireScreenRequest,
}

call!(TermFind, TermFind, FindReq, FindRes);
call!(TermCheck, TermCheck, Empty, CheckRes);
call!(TermEnsureRunning, TermEnsureRunning, Empty, Empty);
call!(
    TermStartSession,
    TermStartSession,
    StartSessionReq,
    WireFound
);
call!(TermStopSession, TermStopSession, SessionReq, Empty);
call!(TermSubmit, TermSubmit, SubmitReq, Empty);
call!(TermSendKeys, TermSendKeys, SendKeysReq, Empty);
call!(TermResize, TermResize, ResizeReq, Empty);
call!(TermPeek, TermPeek, PeekReq, WireScreen);
// Sent unasked by the runner. Not needed in 0.7.
call!(TermChanged, TermChanged, Empty, Empty);

// session.*

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionAt {
    pub at: WireWhere,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionId {
    pub at: WireWhere,
    pub id: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptReq {
    pub at: WireWhere,
    pub id: String,
    pub window: WireWindow,
}
/// No log text: the runner reads its own hook log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentReq {
    pub at: WireWhere,
    pub stored: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExistsRes {
    pub exists: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRes {
    pub sessions: Vec<WireSession>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StampRes {
    pub stamp: Option<StampOf>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StampOf {
    pub size: u64,
    pub modified: WireTime,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdRes {
    pub id: Option<String>,
}

call!(SessionExists, SessionExists, SessionId, ExistsRes);
call!(SessionList, SessionList, SessionAt, ListRes);
call!(
    SessionTranscript,
    SessionTranscript,
    TranscriptReq,
    WireTranscript
);
call!(SessionStamp, SessionStamp, SessionId, StampRes);
call!(SessionCurrent, SessionCurrent, CurrentReq, IdRes);
call!(SessionResumable, SessionResumable, CurrentReq, IdRes);

// files.*

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathReq {
    pub path: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathRes {
    pub path: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntriesRes {
    pub entries: Vec<WireEntry>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadReq {
    pub path: String,
    pub offset: u64,
    /// At most [`crate::MAX_READ`].
    pub max: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadRes {
    /// Base64.
    pub data: String,
}

call!(FilesRealpath, FilesRealpath, PathReq, PathRes);
call!(FilesStat, FilesStat, PathReq, WireStat);
call!(FilesList, FilesList, PathReq, EntriesRes);
call!(FilesRead, FilesRead, ReadReq, ReadRes);
call!(FilesClearHookLog, FilesClearHookLog, PathReq, Empty);

// bot.*

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloReq {
    pub protocol: u32,
    pub runner_version: String,
    pub bot: String,
    pub uid: u32,
    /// The next `seq` the runner will send.
    pub resume_from: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvisionReq {
    pub home: Option<String>,
    pub instruction_file: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvisionRes {
    pub home: String,
}
/// Sent at every start, before the agent starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepareReq {
    pub config_dir: Option<String>,
    /// The agent's `.claude.json` to merge `hasCompletedOnboarding: true` into, keeping every
    /// other key; none for no seed. It sets no folder trust. Where it is depends on the
    /// agent: `<config dir>/.claude.json` when the profile sets the config folder, else
    /// `~/.claude.json`. The sender says which, and the runner writes the file it is given.
    pub seed_claude_onboarding: Option<String>,
    /// Record the trust of the bot's home in this file, only when the user turned on auto
    /// trust. The home is the runner's own, never one that is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust: Option<TrustReq>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustReq {
    pub file: String,
    pub format: TrustFileFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustFileFormat {
    Claude,
    Grok,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepareRes {
    /// Why no trust was recorded, in one line. The start goes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust_problem: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusRes {
    pub runner_version: String,
    /// Whether Herdr answers.
    pub engine_answers: bool,
}
/// A send of the bot's `zuis send`; the node runs it as
/// `POST /v1/bots/{name}/messages` with `from_bot` set to the bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendReq {
    pub to: String,
    pub text: String,
    /// As on the API; the receiver's default when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}
/// An interrupt of a bot that the bot's `zuis` asks for; the node runs it as
/// `POST /v1/bots/{name}/interrupt`, asked by the bot of the connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterruptReq {
    pub to: String,
}
/// The node's answer, as it is, for the runner to hand to `zuis`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendRes {
    pub status: u16,
    pub body: Value,
}

call!(BotHello, BotHello, HelloReq, Empty);
call!(BotProvision, BotProvision, ProvisionReq, ProvisionRes);
call!(BotPrepare, BotPrepare, PrepareReq, PrepareRes);
call!(BotStatus, BotStatus, Empty, StatusRes);
call!(BotSend, BotSend, SendReq, SendRes);
call!(BotInterrupt, BotInterrupt, InterruptReq, SendRes);
