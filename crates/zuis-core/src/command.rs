//! Every channel turns its input into a [`Command`]; only the core runs it (PRN-6).

use std::path::PathBuf;

use crate::binding::Binding;
use crate::error::CoreError;
use crate::key::Key;
use crate::name::{BotName, ProfileName};
use crate::profile::{ProfileInfo, ProfileSpec};
use crate::provider::StartMode;
use crate::status::{SendResult, StatusReason};
use crate::transcript::{SessionSummary, Transcript, Window};

#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Command {
    CreateBot {
        bot: BotName,
        profile: ProfileName,
        home: Option<PathBuf>,
    },
    StartBot {
        bot: BotName,
        mode: StartMode,
        /// Sent once the agent is ready.
        message: Option<String>,
    },
    StopBot {
        bot: BotName,
    },
    /// The home is never removed.
    RemoveBot {
        bot: BotName,
        force: bool,
    },
    SendMessage {
        bot: BotName,
        text: String,
    },
    SendKeys {
        bot: BotName,
        keys: Vec<Key>,
        epoch: Option<u32>,
    },
    PeekBot {
        bot: BotName,
        lines: u16,
    },
    GetBot {
        bot: BotName,
    },
    ListBots {
        query: Option<String>,
        after: Option<BotName>,
        limit: u8,
    },
    GetTranscript {
        bot: BotName,
        window: Window,
    },
    ListSessions {
        bot: BotName,
    },
    ListProfiles,
    CreateProfile {
        profile: ProfileName,
        spec: ProfileSpec,
    },
    RemoveProfile {
        profile: ProfileName,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotView {
    pub binding: Binding,
    pub reason: StatusReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandOutput {
    Bot(BotView),
    /// A start that was asked to send a message. The bot is started whether or
    /// not the message went out.
    StartedWithMessage {
        bot: BotView,
        message: Result<SendResult, CoreError>,
    },
    Bots {
        items: Vec<BotView>,
        next: Option<BotName>,
    },
    Profiles(Vec<ProfileInfo>),
    ProfileCreated(ProfileInfo),
    ProfileRemoved,
    Stopped {
        bot: BotView,
        detail: Option<String>,
    },
    Removed,
    Sent(SendResult),
    KeysSent,
    Transcript(Transcript),
    Sessions(Vec<SessionSummary>),
    Screen {
        bot: BotName,
        text: String,
        epoch: u32,
        at: crate::Timestamp,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    Local,
}

#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub caller: Caller,
}
