//! Every channel turns its input into a [`Command`]; only the core runs it (@ref PRN-6).

use std::path::PathBuf;

use crate::binding::Binding;
use crate::error::CoreError;
use crate::key::Input;
use crate::name::{BotName, ProfileName};
use crate::profile::{ProfileEdit, ProfileInfo, ProfileSpec};
use crate::provider::StartMode;
use crate::registry::Settings;
use crate::status::{SendResult, StatusReason, WaitingFor};
use crate::teams::Teams;
use crate::transcript::{SessionSummary, Transcript, TranscriptStamp, Window};

#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Command {
    CreateBot {
        bot: BotName,
        profile: ProfileName,
        home: Option<PathBuf>,
        /// Where the bot runs; `local` if absent.
        runtime: Option<crate::RuntimeName>,
    },
    StartBot {
        bot: BotName,
        mode: StartMode,
        /// Sent once the agent is ready.
        message: Option<String>,
        /// The bot the message is from (@ref SERVER-6).
        from_bot: Option<BotName>,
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
        /// The bot the message is from (@ref SERVER-6).
        from_bot: Option<BotName>,
        /// The bot's default if absent (@ref CORE-14).
        mode: Option<crate::Mode>,
    },
    /// The messages that wait, and the one being typed (@ref CORE-14).
    ListQueue {
        bot: BotName,
    },
    /// Which messages are in the queue and no more: nothing is asked of the
    /// agent.
    StampQueue {
        bot: BotName,
    },
    /// One waiting message, or every one without an id.
    DeleteQueued {
        bot: BotName,
        id: Option<i64>,
    },
    /// Before another waiting message, or to the end.
    MoveQueued {
        bot: BotName,
        id: i64,
        before: Option<i64>,
    },
    SendKeys {
        bot: BotName,
        keys: Vec<Input>,
        epoch: Option<u32>,
    },
    /// Ends the turn under way; answered with `KeysSent`.
    Interrupt {
        bot: BotName,
    },
    ResizeBot {
        bot: BotName,
        size: PaneSize,
    },
    PeekBot {
        bot: BotName,
        screen: ScreenRequest,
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
    StampTranscript {
        bot: BotName,
    },
    GetTeams,
    ReplaceTeams {
        teams: Teams,
    },
    ListProfiles,
    /// The runtimes of this node, and whether each can be used now.
    ListRuntimes,
    CreateProfile {
        profile: ProfileName,
        spec: ProfileSpec,
        /// Take the command of this profile, of any source, in place of one in `spec`.
        copy_command_from: Option<ProfileName>,
    },
    /// Write a stored profile anew.
    UpdateProfile {
        profile: ProfileName,
        edit: ProfileEdit,
    },
    GetSettings,
    PutSettings(Settings),
    RemoveProfile {
        profile: ProfileName,
    },
}

/// What to read off a bot's screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRequest {
    /// Rows to go back, when not only what is visible is wanted.
    pub lines: u16,
    pub visible: bool,
    /// With the colour codes, and rows as wide as the pane.
    pub ansi: bool,
    /// Also ask how large the pane is.
    pub size: bool,
}

impl ScreenRequest {
    /// Plain text, with wrapped lines joined.
    pub fn text(lines: u16) -> Self {
        Self {
            lines,
            visible: false,
            ansi: false,
            size: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaneSize {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenText {
    pub text: String,
    pub size: Option<PaneSize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotView {
    pub binding: Binding,
    pub reason: StatusReason,
    /// Set for a blocked or unknown bot whose agent runs (@ref CORE-15).
    pub waiting_for: Option<crate::WaitingFor>,
    /// The newest of what zuis did with the bot and what its agent last saved.
    pub last_active_at: Option<crate::Timestamp>,
    /// Where the bot runs.
    pub runtime: crate::RuntimeFacts,
    /// What the runtime keeps after a remove, if it keeps something.
    pub volume: Option<String>,
    /// What a gone bot is missing; `None` for a bot that is not gone.
    pub missing: Option<crate::Missing>,
    /// How many messages wait in the queue.
    pub waiting: usize,
    /// How many waiting messages the start or stop that this answers cancelled.
    pub cancelled: usize,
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
    Runtimes(Vec<crate::RuntimeFacts>),
    ProfileCreated(ProfileInfo),
    ProfileRemoved,
    /// The profile as it is now, and the bots that use it.
    ProfileUpdated {
        profile: ProfileInfo,
        bots: Vec<BotName>,
    },
    Settings(Settings),
    Stopped {
        bot: BotView,
        detail: Option<String>,
    },
    /// The bot is gone. A note says what was left behind, such as a volume.
    Removed {
        left: Option<crate::Removal>,
    },
    Sent(SendResult),
    Queue(QueueView),
    /// Which messages are in the queue, and whether each is being typed.
    QueueStamp(QueueStamp),
    QueueChanged,
    KeysSent,
    Resized,
    Transcript(Transcript),
    TranscriptStamp(TranscriptStamp),
    Sessions(Vec<SessionSummary>),
    Teams(Teams),
    Screen {
        bot: BotName,
        text: String,
        size: Option<PaneSize>,
        epoch: u32,
        at: crate::Timestamp,
    },
}

/// The queue of a bot as it can be told without asking the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueStamp {
    /// The ids, in the order of the queue, and whether each is being typed.
    pub places: Vec<(i64, bool)>,
    /// What the bot's worker saw last; `None` before its first look in a run.
    pub reason: Option<StatusReason>,
    pub waiting_for: Option<WaitingFor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueView {
    pub bot: BotName,
    /// The one being typed first, then the waiting ones, the next one first.
    pub messages: Vec<crate::Queued>,
    /// What the bot is, and so what the messages wait for.
    pub reason: StatusReason,
    pub waiting_for: Option<crate::WaitingFor>,
}

/// Who runs a command (@ref SERVER-5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    Local,
    /// An authenticated caller: the way it came in by (`client-local`, ...) and
    /// its actor, the client's name or the IdP's `sub`, or none for a browser signed in by password. The actor decides nothing.
    Client {
        via: String,
        actor: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct Context {
    pub caller: Caller,
}
