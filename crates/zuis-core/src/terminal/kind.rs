//! One agent program in a terminal. Everything that is true of one program and
//! not of the others is behind [`AgentKind`], which has a crate per program.

use crate::runtime::TrustFile;
use std::path::Path;

use async_trait::async_trait;
use std::sync::Arc;
use std::time::SystemTime;

use crate::error::CoreError;
use crate::files::{BotFiles, FilesError};
use crate::key::Key;
use crate::profile::Profile;
use crate::status::Observed;
use crate::transcript::{SessionSummary, Transcript, Window};

use super::{Screen, StateHint};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigDirVar {
    /// The environment variable that moves it.
    pub var: &'static str,
    /// Where it is under the user's home without the variable.
    pub default: &'static str,
}

/// What a profile of this kind may set, and may not put in its command.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProfileRules {
    pub model_flag: Option<&'static str>,
    pub permission_flag: Option<&'static str>,
    /// Used when a profile sets no permission mode.
    pub default_permission_mode: Option<&'static str>,
    /// Flags zuis passes itself.
    pub reserved_flags: &'static [&'static str],
}

/// The profile that exists without a config file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinProfile {
    pub name: &'static str,
    pub command: &'static str,
    pub description: &'static str,
}

/// A key that would leave the bot unusable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusedKey {
    pub key: Key,
    /// Said to whoever sent it.
    pub why: &'static str,
}

/// Which conversation a start is for. Ids are UUIDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conversation<'a> {
    /// A new one, under the id zuis picked (@ref PRN-4).
    New(&'a str),
    Resume(&'a str),
    /// The one zuis started, when there is no id of it.
    Continue,
}

#[derive(Debug, Clone, Copy)]
pub struct LaunchInput<'a> {
    pub profile: &'a Profile,
    pub conversation: Conversation<'a>,
    /// Where the hook log of the bot is, as the runtime says (@ref CORE-13).
    pub hook_log: &'a Path,
    /// The name of the bot, which the agent is told (@ref CLI-4).
    pub bot: &'a str,
}

/// What to run for one start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The conversation it is, if the program can be told which.
    pub session: Option<String>,
}

/// Where a program keeps what it saves about one bot, and how to reach it.
#[derive(Clone, Copy)]
pub struct Where<'a> {
    /// Unknown before the first start, and for a program without one.
    pub config_dir: Option<&'a Path>,
    pub home: &'a Path,
    /// The files of the bot, wherever the bot runs (@ref CORE-13).
    pub files: &'a dyn BotFiles,
}

impl std::fmt::Debug for Where<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Where")
            .field("config_dir", &self.config_dir)
            .field("home", &self.home)
            .finish_non_exhaustive()
    }
}

/// Runs a read of files on a thread made for blocking, so that the thread
/// that asked is free for other bots meanwhile. A panic in `read` is raised
/// again in the caller.
pub async fn blocking<T: Send + 'static>(read: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(read).await {
        Ok(value) => value,
        Err(e) => match e.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            Err(e) => panic!("a read of files was cancelled: {e}"),
        },
    }
}

/// [`blocking`] for a read that can fail: a panic in it is an error of the
/// caller's, as `Internal`, as it was before reads were async.
pub async fn try_blocking<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    match tokio::task::spawn_blocking(read).await {
        Ok(result) => result,
        Err(e) => Err(CoreError::new(
            crate::error::ErrorCode::Internal,
            format!("a read of files failed: {e}"),
        )),
    }
}

/// The log a program's hook appends to, to tell zuis which conversation it is in.
#[async_trait]
pub trait HookLog: Send + Sync {
    /// Empties the log before an agent is started.
    async fn clear(&self, files: &dyn BotFiles, path: &Path) -> Result<(), FilesError>;
    async fn read(&self, files: &dyn BotFiles, path: &Path) -> Option<String>;
    /// The bot is gone: what is kept of its log goes. The file goes with the
    /// runtime's `destroy`.
    fn forget(&self, path: &Path);
}

/// The conversations a program has saved. The calls read files, and do it
/// without blocking the thread that makes them.
#[async_trait]
pub trait SessionStore: Send + Sync {
    async fn exists(&self, at: Where<'_>, id: &str) -> bool;
    /// The newest first, without `is_active`, which the caller knows.
    async fn list(&self, at: Where<'_>) -> Vec<SessionSummary>;
    async fn transcript(
        &self,
        at: Where<'_>,
        id: &str,
        window: Window,
    ) -> Result<Transcript, CoreError>;
    /// The size of a conversation and when it last changed.
    async fn stamp(&self, at: Where<'_>, id: &str) -> Option<(u64, SystemTime)>;
    /// The id the agent is in now: from the hook log, else from the files.
    async fn current(
        &self,
        at: Where<'_>,
        log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String>;
    /// The id `continue` resumes: the newest one of this run that was saved.
    async fn resumable(
        &self,
        at: Where<'_>,
        log: Option<&str>,
        stored: Option<&str>,
    ) -> Option<String>;
    /// `None` for a program zuis gives no hook.
    fn hook_log(&self) -> Option<&dyn HookLog> {
        None
    }
}

pub trait AgentKind: Send + Sync {
    /// What a profile's `kind` says.
    fn name(&self) -> &'static str;
    /// The foreground process that proves the agent is there.
    fn process(&self) -> &'static str;
    /// The agent name the engine reports. Without one, readiness is unknown.
    fn engine_agent(&self) -> Option<&'static str>;
    fn instruction_file(&self) -> &'static str;
    fn config_dir(&self) -> Option<ConfigDirVar> {
        None
    }
    /// The file a start records the trust of the home in. `config_dir` is the one this start
    /// uses, `explicit` whether the agent is given it, `user_home` the home of the user the
    /// agent runs as.
    fn trust_file(
        &self,
        _config_dir: &Path,
        _explicit: bool,
        _user_home: &Path,
    ) -> Option<TrustFile> {
        None
    }
    fn profile_rules(&self) -> ProfileRules {
        ProfileRules::default()
    }
    fn builtin_profile(&self) -> Option<BuiltinProfile> {
        None
    }
    fn launch(&self, input: &LaunchInput) -> Result<Launch, CoreError>;
    /// Whether the engine's hint is not enough, so a look with this hint reads
    /// the screen too (@ref CORE-15).
    fn reads_screen(&self, _hint: StateHint) -> bool {
        false
    }
    /// What the screen says, asked only if [`AgentKind::reads_screen`]. `None`
    /// keeps the engine's hint.
    fn screen_reason(&self, _screen: &Screen) -> Option<Observed> {
        None
    }
    /// Whether the input box holds text, also while the agent works. Nothing is
    /// typed then, since it would join that text.
    fn holds_draft(&self, _screen: &Screen) -> bool {
        false
    }
    /// Whether the input box is on the screen, so that what it holds is known.
    /// Without it nothing is steered.
    fn has_composer(&self, _screen: &Screen) -> bool {
        false
    }
    /// The file of the config directory that says whether the program takes
    /// text while it works.
    fn steer_file(&self) -> Option<&'static str> {
        None
    }
    /// Whether text typed while it works joins the turn (@ref CORE-14). `file`
    /// is the content of [`AgentKind::steer_file`], empty if there is none.
    fn steers(&self, _file: &str) -> bool {
        false
    }
    /// Typed to ask the agent to exit.
    fn exit_text(&self) -> Option<&'static str> {
        None
    }
    /// The key that ends the turn under way and leaves the program running.
    fn interrupt_key(&self) -> Key {
        Key::Escape
    }
    /// Whether the interrupt key, with text in the input box, empties the box
    /// and leaves the turn running. It then goes only to a box read empty.
    fn interrupt_clears_box(&self) -> bool {
        false
    }
    /// The key that empties the input box of what the interrupt key brought
    /// back into it; `None` where nothing comes back.
    fn clear_key(&self) -> Option<Key> {
        None
    }
    fn refused_keys(&self) -> &'static [RefusedKey] {
        &[]
    }
    /// `None`: no transcript and no list of sessions.
    fn sessions(&self) -> Option<Arc<dyn SessionStore>> {
        None
    }
    fn session_query(&self) -> Option<&dyn SessionQuery> {
        None
    }
}

/// For a program whose screen alone tells which conversation it is in, after
/// the person or zuis turned it to another one.
pub trait SessionQuery: Send + Sync {
    /// Typed at a ready agent to make it say which.
    fn command(&self) -> &'static str;
    /// The id, if the screen ends with the answer.
    fn answer(&self, screen: &str) -> Option<String>;
    /// Whether sending this message starts another conversation.
    fn starts_conversation(&self, message: &str) -> bool;
}

/// The kinds zuisd knows.
#[derive(Clone, Default)]
pub struct KindTable(Vec<Arc<dyn AgentKind>>);

impl KindTable {
    pub fn new(kinds: Vec<Arc<dyn AgentKind>>) -> Self {
        Self(kinds)
    }

    pub fn get(&self, kind: &str) -> Option<&Arc<dyn AgentKind>> {
        self.0.iter().find(|k| k.name() == kind)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn AgentKind>> {
        self.0.iter()
    }

    pub fn with(mut self, kind: Arc<dyn AgentKind>) -> Self {
        self.0.push(kind);
        self
    }
}
