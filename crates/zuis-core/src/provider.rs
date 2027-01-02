//! How the core drives an agent, whatever it runs in.

use async_trait::async_trait;

use crate::TranscriptStamp;
use crate::binding::{AgentBinding, Binding};
use crate::command::{PaneSize, ScreenRequest, ScreenText};
use crate::error::{CoreError, ErrorCode};
use crate::key::{Input, Key};
use crate::name::{BotName, SessionId};
use crate::profile::Profile;
use crate::runtime::RuntimeName;
use crate::status::{Delivery, Observed};
use crate::transcript::{SessionSummary, Transcript, Window};

/// What a provider sets up for a new bot.
#[derive(Debug, Clone)]
pub struct NewAgent {
    pub agent: AgentBinding,
    /// The file in the home that tells the agent who it is.
    pub instruction_file: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartMode {
    Fresh,
    /// Resume the conversation zuis started for this bot.
    Continue,
    /// Resume a conversation of this bot's home that the user names (@ref PRN-4).
    Resume(SessionId),
}

#[derive(Debug, Clone)]
pub enum StartEnd {
    Running(Observed),
    /// Not ready in time, with the last screen. The agent may still come up.
    TimedOut(String),
}

#[derive(Debug, Clone)]
pub struct Started {
    /// The binding to store from now on.
    pub agent: AgentBinding,
    pub end: StartEnd,
    /// See `Binding::can_steer`.
    pub can_steer: Option<bool>,
}

/// What the terminal of a bot shows, read for a key that is to be pressed into
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glance {
    pub session: String,
    pub turn: Turn,
    pub composer: Composer,
    /// The screen itself shows work, not only the engine's hint.
    pub seen_working: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Turn {
    /// A turn is under way.
    Working,
    /// No turn, and no question.
    Ready,
    /// A question, a picker, or a draft with no turn under way; said in words.
    Blocked(String),
    NotRunning,
    /// It cannot be told, so no key goes.
    Unsettled,
}

/// The input box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Composer {
    Empty,
    /// Text that somebody typed, or that came back; a suggestion is none.
    Text,
    Unreadable,
}

/// The keys of a kind for a turn under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnKeys {
    /// Ends the turn.
    pub interrupt: Key,
    /// With text in the box `interrupt` only empties it, so it goes to none
    /// but a box read empty.
    pub needs_empty_box: bool,
    /// Empties the input box, where the interrupt can fill it.
    pub clear: Option<Key>,
}

/// Where `prepare` found that a message may be typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub session: String,
}

#[async_trait]
pub trait AgentProvider: Send + Sync {
    /// Matches [`AgentBinding::provider`] of the bots it drives.
    fn provider_kind(&self) -> &'static str;
    /// `None` if this provider does not run the profile's kind.
    /// `runtime` is where the bot will run.
    fn bind(&self, bot: &BotName, profile: &Profile, runtime: &RuntimeName) -> Option<NewAgent>;
    /// Whether a bot of `profile` can run in `runtime`: asked at create and again at start (the
    /// profile may have changed). An error is `profile_not_for_runtime` and names the profile.
    fn check_profile(&self, _profile: &Profile, _runtime: &RuntimeName) -> Result<(), CoreError> {
        Ok(())
    }
    /// An error means nothing about the bot's record should change.
    async fn start(
        &self,
        binding: &Binding,
        profile: &Profile,
        mode: StartMode,
    ) -> Result<Started, CoreError>;
    /// Returns a note if the bot is stopped but something was left behind.
    async fn stop(&self, binding: &Binding) -> Result<Option<String>, CoreError>;
    /// Refuses a text that `send` would refuse whatever the agent is doing, so
    /// that a start with a message can fail before anything is started.
    fn check_message(&self, _text: &str) -> Result<(), CoreError> {
        Ok(())
    }
    /// Whether `ask_session` has something to ask after this message.
    fn asks_after(&self, _binding: &Binding, _sent: &str) -> bool {
        false
    }
    /// Looks whether a message may be typed now: two looks say ready, and one
    /// pane has the expected process. An error says why not.
    async fn prepare(&self, binding: &Binding) -> Result<Ready, CoreError>;
    /// Where a message may be typed into the turn under way: one look that
    /// reads the screen whatever the engine's hint says. An error means nothing
    /// may be typed.
    async fn prepare_steer(&self, binding: &Binding) -> Result<Ready, CoreError> {
        let glance = self.glance(binding).await?;
        if glance.turn != Turn::Working || glance.composer != Composer::Empty {
            return Err(CoreError::new(
                ErrorCode::BotNotReady,
                format!("{}: not at a turn that takes text", binding.bot),
            ));
        }
        Ok(Ready {
            session: glance.session,
        })
    }

    /// One look at the bot's terminal that reads the screen whatever the
    /// engine's hint says.
    async fn glance(&self, _binding: &Binding) -> Result<Glance, CoreError> {
        Err(CoreError::new(
            ErrorCode::Unsupported,
            "this agent has no screen to read",
        ))
    }

    fn turn_keys(&self, _binding: &Binding) -> Result<TurnKeys, CoreError> {
        Err(CoreError::new(
            ErrorCode::Unsupported,
            "this agent has no turn to interrupt",
        ))
    }

    /// Presses one key at what `glance` found.
    async fn press(&self, _binding: &Binding, _session: &str, _key: Key) -> Result<(), CoreError> {
        Err(CoreError::new(
            ErrorCode::Unsupported,
            "this agent takes no keys",
        ))
    }

    /// Types a message at what `prepare` found. `from_bot` is the bot the
    /// message is from, which tags it (@ref CORE-4). `engine_unavailable` and
    /// `bot_missing` say that nothing was typed.
    async fn type_in(
        &self,
        binding: &Binding,
        ready: &Ready,
        text: &str,
        from_bot: Option<&BotName>,
    ) -> Result<Delivery, CoreError>;
    async fn send(
        &self,
        binding: &Binding,
        text: &str,
        from_bot: Option<&BotName>,
    ) -> Result<Delivery, CoreError> {
        let ready = self.prepare(binding).await?;
        self.type_in(binding, &ready, text, from_bot).await
    }
    /// One look at a started bot.
    async fn observe(&self, binding: &Binding) -> Observed;
    /// Whether the place the bot ran in was removed outside zuis (@ref CORE-11). Asked also for a
    /// bot that is created or stopped, since its start would be refused.
    async fn runtime_gone(&self, _binding: &Binding) -> Option<crate::Missing> {
        None
    }
    async fn peek(
        &self,
        binding: &Binding,
        request: &ScreenRequest,
    ) -> Result<ScreenText, CoreError>;

    /// The record to keep if the agent has turned to another conversation.
    async fn follow(&self, _binding: &Binding) -> Option<AgentBinding> {
        None
    }
    /// The record to keep once a running agent was asked which conversation it
    /// is in. `sent` is the message just delivered; without one the bot is about
    /// to be stopped.
    async fn ask_session(&self, _binding: &Binding, _sent: Option<&str>) -> Option<AgentBinding> {
        None
    }
    /// What would be left behind if the bot were removed now: a name, such as a
    /// volume. `None` when nothing is.
    fn kept_name(&self, _binding: &Binding) -> Option<String> {
        None
    }

    /// The bot is gone: whatever was kept for it can go. A note says what was
    /// left behind or could not be removed.
    async fn forget(&self, _binding: &Binding) -> Option<crate::Removal> {
        None
    }
    async fn transcript(
        &self,
        _binding: &Binding,
        _window: Window,
    ) -> Result<Transcript, CoreError> {
        Err(unsupported("a transcript of this kind of agent"))
    }
    /// Nothing, for a kind of agent without transcripts.
    async fn transcript_stamp(&self, _binding: &Binding) -> Result<TranscriptStamp, CoreError> {
        Ok(TranscriptStamp::default())
    }
    /// When the agent last saved something of the conversation it is in.
    async fn last_write(&self, _binding: &Binding) -> Option<crate::Timestamp> {
        None
    }
    async fn sessions(&self, _binding: &Binding) -> Result<Vec<SessionSummary>, CoreError> {
        Err(unsupported("the sessions of this kind of agent"))
    }

    fn control(&self) -> Option<&dyn TerminalControl> {
        None
    }
}

/// Keys are separate from messages: they are how a person answers a dialog.
#[async_trait]
pub trait TerminalControl: Send + Sync {
    /// The core has already checked the epoch and holds the bot's lock.
    async fn send_keys(
        &self,
        binding: &Binding,
        keys: &[Input],
        epoch: u32,
    ) -> Result<(), CoreError>;
    /// The size of what the agent draws on. The core holds the bot's lock.
    async fn resize(&self, binding: &Binding, size: PaneSize) -> Result<(), CoreError>;
}

pub(crate) fn unsupported(what: &str) -> CoreError {
    CoreError::new(ErrorCode::Unsupported, format!("{what} is not supported"))
}
