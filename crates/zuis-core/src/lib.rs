//! Core types and command handling.
//!
//! Everything outside the [`terminal`] module knows nothing about terminals (@ref PRN-7).

pub mod binding;
pub mod command;
mod core;
pub mod error;
pub mod files;
mod gate;
pub mod guide;
pub mod key;
pub mod name;
pub mod profile;
pub mod provider;
mod queue;
pub mod registry;
pub mod runtime;
pub mod sendlog;
pub mod status;
pub mod teams;
pub mod terminal;
pub mod transcript;

pub use self::core::{Core, DEFAULT_MAX_MESSAGE, MAX_MESSAGE_CAP};
pub use binding::{AgentBinding, Binding, Lifecycle};
pub use command::{
    BotView, Caller, Command, CommandOutput, Context, PaneSize, QueueStamp, QueueView,
    ScreenRequest, ScreenText,
};
pub use error::{CoreError, ErrorCode};
pub use files::{BotFiles, Entry, FileType, FilesError, MAX_READ, NoFiles, Stat};
pub use key::{Input, Key};
pub use name::{BotName, ProfileName, SessionId};
pub use profile::{
    KindName, Profile, ProfileEdit, ProfileInfo, ProfileSet, ProfileSource, ProfileSpec,
    WhileWorking,
};
pub use provider::{AgentProvider, NewAgent, Ready, StartEnd, StartMode, Started, TerminalControl};
pub use queue::{Added, CancelReason, Mode, NewMessage, Outcome, Queued, SendQueue, Waiting};
pub use registry::{BotRegistry, HomeMaker, ProfileStore, Settings, SettingsStore};
pub use runtime::{
    AgentEnv, Availability, BotRef, Leftover, Missing, NewBot, Provisioned, Removal, RunAs,
    RunnerToken, RunnerTokens, Runtime, RuntimeFacts, RuntimeName, RuntimeSet, RuntimeStatus,
    StartContext, TrustFile, TrustFormat, UserNamespace,
};
pub use sendlog::{LogState, SendLog, SendRecord, sender_text};
pub use status::{
    BotStatus, Delivery, Observed, SendOutcome, SendResult, StatusReason, WaitingFor,
};
pub use teams::{Team, Teams};
pub use time::OffsetDateTime as Timestamp;
pub use transcript::{
    SessionSummary, ToolCall, Transcript, TranscriptStamp, Turn, TurnRole, Usage, Window,
};
