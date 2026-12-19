//! Every channel turns its input into a [`Command`]; only the core runs it.

use std::path::PathBuf;

use crate::binding::Binding;
use crate::key::Key;
use crate::name::{BotName, ProfileName};
use crate::profile::ProfileInfo;
use crate::provider::StartMode;
use crate::status::{SendResult, StatusReason};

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
    ListProfiles,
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
    Bots {
        items: Vec<BotView>,
        next: Option<BotName>,
    },
    Profiles(Vec<ProfileInfo>),
    Stopped {
        bot: BotView,
        detail: Option<String>,
    },
    Removed,
    Sent(SendResult),
    KeysSent,
    Screen {
        bot: BotName,
        text: String,
        epoch: u32,
        at: crate::Timestamp,
    },
}

/// Who asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    Local,
}

#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub caller: Caller,
}
