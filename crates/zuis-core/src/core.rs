//! The layer every kind of bot shares. It knows bots, profiles, locks and
//! limits, and nothing about where an agent runs (@ref CORE-1).

mod queued;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use crate::binding::{Binding, Lifecycle};
use crate::command::{
    BotView, Command, CommandOutput, Context, PaneSize, ScreenRequest, ScreenText,
};
use crate::error::{CoreError, ErrorCode};
use crate::gate::{Flag, Gate, Operation};
use crate::key::{Input, Key};
use crate::name::{BotName, ProfileName};
use crate::profile::{ProfileEdit, ProfileSpec};
use crate::provider::{AgentProvider, StartEnd, StartMode, unsupported};
use crate::queue::{CancelReason, Mode, SendQueue};
use crate::registry::{BotRegistry, ProfileStore, SettingsStore};
use crate::runtime::{NewBot, RuntimeFacts, RuntimeName, RuntimeSet};
use crate::sendlog::{LogState, SendLog, SendRecord};
use crate::status::{Delivery, Observed, SendOutcome, SendResult, StatusReason};

pub const DEFAULT_MAX_MESSAGE: usize = 32 * 1024;
/// Engines drop much larger requests without an answer.
pub const MAX_MESSAGE_CAP: usize = 512 * 1024;
const LOCK_WAIT: Duration = Duration::from_secs(5);
/// For a start, a stop and a remove, which wait for a delivery in hand. To a
/// stop or a remove a delivery gives way before it types, so what is left is one
/// call that types: 5 seconds through a runner, 10 on a local socket.
const DELIVERY_WAIT: Duration = Duration::from_secs(15);
const PAGE: usize = 50;
const MAX_KEYS: usize = 64;
/// The most characters of literal text in one request.
const MAX_KEY_TEXT: usize = 10_000;
const PANE_COLS: std::ops::RangeInclusive<u16> = 40..=300;
const PANE_ROWS: std::ops::RangeInclusive<u16> = 10..=100;
const MAX_LINES: u16 = 1000;

type Gates = Mutex<HashMap<BotName, Arc<Gate>>>;

pub struct Core {
    registry: Arc<dyn BotRegistry>,
    runtimes: Arc<RuntimeSet>,
    profiles: Arc<dyn ProfileStore>,
    /// Read while a bot is made from a profile, written while one is removed:
    /// a bot not yet recorded would otherwise not count as using it.
    profile_use: tokio::sync::RwLock<()>,
    settings: Option<Arc<dyn SettingsStore>>,
    providers: Vec<Arc<dyn AgentProvider>>,
    max_message: usize,
    send_log: Option<Arc<dyn SendLog>>,
    queue: Option<Arc<dyn SendQueue>>,
    /// Itself, for the workers of the queue; set by `start_queue`.
    me: OnceLock<Weak<Core>>,
    say: Box<dyn Fn(&str) + Send + Sync>,
    gates: Gates,
    /// When this core was made.
    began: tokio::time::Instant,
    /// The bots a start is under way for.
    starting: std::sync::Mutex<HashSet<BotName>>,
}

impl Core {
    pub fn new(
        registry: Arc<dyn BotRegistry>,
        runtimes: Arc<RuntimeSet>,
        profiles: Arc<dyn ProfileStore>,
        providers: Vec<Arc<dyn AgentProvider>>,
    ) -> Self {
        Self {
            registry,
            runtimes,
            profiles,
            profile_use: tokio::sync::RwLock::new(()),
            settings: None,
            providers,
            max_message: DEFAULT_MAX_MESSAGE,
            send_log: None,
            queue: None,
            me: OnceLock::new(),
            say: Box::new(|_| {}),
            gates: Gates::default(),
            began: tokio::time::Instant::now(),
            starting: std::sync::Mutex::default(),
        }
    }

    /// Sets the message limit in bytes, up to [`MAX_MESSAGE_CAP`].
    pub fn with_max_message(mut self, bytes: usize) -> Self {
        self.max_message = bytes.min(MAX_MESSAGE_CAP);
        self
    }

    /// Keeps the settings. Without this there are none to read or write.
    pub fn with_settings(mut self, settings: Arc<dyn SettingsStore>) -> Self {
        self.settings = Some(settings);
        self
    }

    /// Gives the send log that each message after step 2 of the gate is
    /// recorded in (@ref SERVER-6).
    pub fn with_send_log(mut self, log: Arc<dyn SendLog>) -> Self {
        self.send_log = Some(log);
        self
    }

    pub async fn execute(
        &self,
        context: &Context,
        command: Command,
    ) -> Result<CommandOutput, CoreError> {
        match command {
            Command::CreateBot {
                bot,
                profile,
                home,
                runtime,
            } => self.create(bot, profile, home, runtime).await,
            Command::StartBot {
                bot,
                mode,
                message,
                from_bot,
            } => {
                self.start(context, bot, mode, message.as_deref(), from_bot.as_ref())
                    .await
            }
            Command::StopBot { bot } => self.stop(bot).await,
            Command::RemoveBot { bot, force } => self.remove(bot, force).await,
            Command::ListQueue { bot } => self.list_queue(bot).await,
            Command::StampQueue { bot } => self.stamp_queue(bot).await,
            Command::DeleteQueued { bot, id } => self.delete_queued(bot, id).await,
            Command::MoveQueued { bot, id, before } => self.move_queued(bot, id, before).await,
            Command::SendMessage {
                bot,
                text,
                from_bot,
                mode,
            } => {
                if mode == Some(Mode::Now) {
                    return Err(CoreError::new(
                        ErrorCode::InvalidRequest,
                        "this zuisd takes the modes queue and steer",
                    ));
                }
                self.send(context, bot, &text, from_bot.as_ref(), mode)
                    .await
            }
            Command::SendKeys { bot, keys, epoch } => self.send_keys(bot, &keys, epoch).await,
            Command::Interrupt { bot } => self.interrupt(bot).await,
            Command::ResizeBot { bot, size } => self.resize(bot, size).await,
            Command::PeekBot { bot, screen } => self.peek(bot, screen).await,
            Command::GetBot { bot } => {
                let binding = self.followed(self.record(&bot)?).await?;
                Ok(CommandOutput::Bot(self.view(binding).await?))
            }
            Command::ListBots {
                query,
                after,
                limit,
            } => self.list(query, after, limit).await,
            Command::GetTranscript { bot, window } => {
                let binding = self.followed(self.record(&bot)?).await?;
                let provider = self.provider(&binding)?;
                let transcript = provider.transcript(&binding, window).await?;
                Ok(CommandOutput::Transcript(transcript))
            }
            Command::StampTranscript { bot } => {
                let binding = self.followed(self.record(&bot)?).await?;
                let stamp = self.provider(&binding)?.transcript_stamp(&binding).await?;
                Ok(CommandOutput::TranscriptStamp(stamp))
            }
            Command::ListSessions { bot } => {
                let binding = self.followed(self.record(&bot)?).await?;
                let sessions = self.provider(&binding)?.sessions(&binding).await?;
                Ok(CommandOutput::Sessions(sessions))
            }
            Command::GetTeams => Ok(CommandOutput::Teams(self.registry.teams())),
            Command::ReplaceTeams { teams } => {
                let stored = self.registry.replace_teams(teams.checked()?)?;
                Ok(CommandOutput::Teams(stored))
            }
            Command::ListProfiles => Ok(CommandOutput::Profiles(self.profiles.list())),
            Command::ListRuntimes => Ok(CommandOutput::Runtimes(self.runtimes.facts())),
            Command::CreateProfile {
                profile,
                spec,
                copy_command_from,
            } => self.create_profile(&profile, spec, copy_command_from.as_ref()),
            Command::UpdateProfile { profile, edit } => self.update_profile(&profile, edit).await,
            Command::GetSettings => Ok(CommandOutput::Settings(self.settings_store()?.settings())),
            Command::PutSettings(settings) => {
                self.settings_store()?.set_settings(settings).await?;
                Ok(CommandOutput::Settings(settings))
            }
            Command::RemoveProfile { profile } => self.remove_profile(&profile).await,
        }
    }

    fn record(&self, bot: &BotName) -> Result<Binding, CoreError> {
        self.registry
            .get(bot)
            .ok_or_else(|| CoreError::new(ErrorCode::BotNotFound, format!("no bot named {bot}")))
    }

    fn started(&self, bot: &BotName) -> Result<Binding, CoreError> {
        let binding = self.record(bot)?;
        if binding.lifecycle != Lifecycle::Started {
            return Err(CoreError::new(
                ErrorCode::BotNotStarted,
                format!("{bot} is not started"),
            ));
        }
        Ok(binding)
    }

    fn provider(&self, binding: &Binding) -> Result<&Arc<dyn AgentProvider>, CoreError> {
        self.providers
            .iter()
            .find(|p| p.provider_kind() == binding.agent.provider())
            .ok_or_else(|| unsupported(binding.agent.provider()))
    }

    /// One operation at a time per bot; different bots run side by side.
    async fn lock(&self, bot: &BotName) -> Result<Operation, CoreError> {
        self.lock_for(bot, LOCK_WAIT).await
    }

    async fn lock_for(&self, bot: &BotName, wait: Duration) -> Result<Operation, CoreError> {
        self.gate(bot)
            .operation(wait)
            .await
            .ok_or_else(|| CoreError::new(ErrorCode::BotBusy, format!("{bot} is busy")))
    }

    /// Keeps the record up with the agent. The caller holds the bot's lock.
    async fn refresh(&self, mut binding: Binding) -> Result<Binding, CoreError> {
        if binding.lifecycle == Lifecycle::Created {
            return Ok(binding);
        }
        if let Some(agent) = self.provider(&binding)?.follow(&binding).await {
            binding.agent = agent;
            self.registry.save(&binding)?;
        }
        Ok(binding)
    }

    /// Keeps what a running agent answers about its conversation. The caller
    /// holds the bot's lock.
    async fn asked(&self, mut binding: Binding, sent: Option<&str>) -> Result<Binding, CoreError> {
        let provider = self.provider(&binding)?;
        if let Some(agent) = provider.ask_session(&binding, sent).await {
            binding.agent = agent;
            self.registry.save(&binding)?;
        }
        Ok(binding)
    }

    /// The same for a read, which must not wait: while something else works on
    /// the bot, the answer is followed but not stored.
    async fn followed(&self, mut binding: Binding) -> Result<Binding, CoreError> {
        match self.gate(&binding.bot).read() {
            // Read again: it may have changed before the lock was taken.
            Some(_guard) => self.refresh(self.record(&binding.bot)?).await,
            None => {
                if binding.lifecycle != Lifecycle::Created
                    && let Some(agent) = self.provider(&binding)?.follow(&binding).await
                {
                    binding.agent = agent;
                }
                Ok(binding)
            }
        }
    }

    /// What a gone bot is missing: asked only when its reason is `gone`.
    async fn missing(&self, binding: &Binding, reason: StatusReason) -> Option<crate::Missing> {
        if reason != StatusReason::Gone {
            return None;
        }
        self.provider(binding).ok()?.runtime_gone(binding).await
    }

    /// What the runtime keeps of the bot after a remove.
    fn kept_name(&self, binding: &Binding) -> Option<String> {
        self.provider(binding).ok()?.kept_name(binding)
    }

    /// What the runtime of a bot says of itself.
    fn facts(&self, runtime: &RuntimeName) -> RuntimeFacts {
        self.runtimes
            .get(runtime)
            .map_or_else(|| RuntimeFacts::unknown(runtime.clone()), |r| r.facts())
    }

    async fn view(&self, binding: Binding) -> Result<BotView, CoreError> {
        let seen: Observed = match binding.lifecycle {
            // A bot whose container or volume was removed outside zuis is `gone`, started or not.
            Lifecycle::Created | Lifecycle::Stopped
                if self
                    .provider(&binding)?
                    .runtime_gone(&binding)
                    .await
                    .is_some() =>
            {
                StatusReason::Gone.into()
            }
            Lifecycle::Created => StatusReason::Created.into(),
            Lifecycle::Stopped => StatusReason::Stopped.into(),
            Lifecycle::Started => self.provider(&binding)?.observe(&binding).await,
        };
        let written = match self.provider(&binding) {
            Ok(provider) => provider.last_write(&binding).await,
            Err(_) => None,
        };
        // `None` sorts below every time.
        let last_active_at = binding.last_active_at.max(written);
        let waiting = self.waiting_count(&binding.bot).await?;
        Ok(BotView {
            runtime: self.facts(&binding.runtime),
            volume: self.kept_name(&binding),
            missing: self.missing(&binding, seen.reason).await,
            binding,
            reason: seen.reason,
            waiting_for: seen.waiting_for,
            last_active_at,
            waiting,
            cancelled: 0,
        })
    }

    /// Notes that something just went to the bot. The caller holds its lock.
    /// What went out is out, so a failure to store this fails nothing.
    fn touch(&self, mut binding: Binding, at: crate::Timestamp) {
        binding.last_active_at = Some(at);
        let _ = self.registry.save(&binding);
    }

    async fn create(
        &self,
        bot: BotName,
        profile: ProfileName,
        home: Option<PathBuf>,
        runtime: Option<RuntimeName>,
    ) -> Result<CommandOutput, CoreError> {
        let _guard = self.lock(&bot).await?;
        let runtime_name = runtime.unwrap_or_default();
        let runtime = self.runtimes.get(&runtime_name).ok_or_else(|| {
            let names: Vec<String> = self.runtimes.iter().map(|r| r.name().to_string()).collect();
            CoreError::new(
                ErrorCode::RuntimeUnknown,
                format!(
                    "no runtime {runtime_name}; the runtimes are {}",
                    names.join(", ")
                ),
            )
        })?;
        if self.registry.get(&bot).is_some() {
            return Err(CoreError::new(
                ErrorCode::BotExists,
                format!("{bot} already exists"),
            ));
        }
        let _using = self.profile_use.read().await;
        let profile = self.profiles.get(&profile).ok_or_else(|| {
            CoreError::new(ErrorCode::ProfileUnknown, format!("no profile {profile}"))
        })?;
        for provider in &self.providers {
            provider.check_profile(&profile, &runtime_name)?;
        }
        let new = self
            .providers
            .iter()
            .find_map(|p| p.bind(&bot, &profile, &runtime_name))
            .ok_or_else(|| {
                CoreError::new(
                    ErrorCode::ProfileUnknownKind,
                    format!("unknown kind {}", profile.kind.0),
                )
            })?;
        let made = runtime
            .provision(&NewBot {
                bot: &bot,
                home,
                label: match &new.agent {
                    crate::binding::AgentBinding::Terminal(t) => Some(&t.label),
                },
                instruction_file: &new.instruction_file,
            })
            .await?;
        let binding = Binding {
            bot,
            profile: profile.name.clone(),
            kind: profile.kind.clone(),
            home: made.home,
            agent: new.agent,
            runtime: runtime_name,
            boxed: made.boxed,
            lifecycle: Lifecycle::Created,
            while_working: profile.while_working,
            can_steer: None,
            agent_seen: false,
            epoch: 0,
            created_at: crate::Timestamp::now_utc(),
            last_active_at: None,
        };
        if let Err(e) = self.registry.save(&binding) {
            // What the runtime made for the bot goes again, such as a volume.
            if let Ok(provider) = self.provider(&binding) {
                provider.forget(&binding).await;
            }
            return Err(e);
        }
        Ok(CommandOutput::Bot(self.view(binding).await?))
    }

    fn create_profile(
        &self,
        name: &ProfileName,
        mut spec: ProfileSpec,
        copy_command_from: Option<&ProfileName>,
    ) -> Result<CommandOutput, CoreError> {
        if let Some(from) = copy_command_from {
            let source = self.profiles.get(from).ok_or_else(|| {
                CoreError::new(ErrorCode::ProfileNotFound, format!("no profile {from}"))
            })?;
            if source.kind.0 != spec.kind {
                return Err(CoreError::new(
                    ErrorCode::InvalidRequest,
                    format!(
                        "profile {from} is of kind {}, so its command does not fit",
                        source.kind.0
                    ),
                ));
            }
            spec.command = source.command;
        }
        let info = self.profiles.create(name, spec)?;
        Ok(CommandOutput::ProfileCreated(info))
    }

    async fn update_profile(
        &self,
        name: &ProfileName,
        edit: ProfileEdit,
    ) -> Result<CommandOutput, CoreError> {
        // No bot is made meanwhile, so the answer names all that use it.
        let _editing = self.profile_use.write().await;
        let profile = self.profiles.update(name, edit)?;
        let mut bots: Vec<BotName> = self
            .registry
            .list()
            .into_iter()
            .filter(|binding| binding.profile == *name)
            .map(|binding| binding.bot)
            .collect();
        bots.sort();
        Ok(CommandOutput::ProfileUpdated { profile, bots })
    }

    fn settings_store(&self) -> Result<&dyn SettingsStore, CoreError> {
        self.settings
            .as_deref()
            .ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "this node keeps no settings"))
    }

    async fn remove_profile(&self, name: &ProfileName) -> Result<CommandOutput, CoreError> {
        let _removing = self.profile_use.write().await;
        self.profiles.remove(name)?;
        Ok(CommandOutput::ProfileRemoved)
    }

    // Start, stop and remove: @ref CORE-6.
    async fn start(
        &self,
        context: &Context,
        bot: BotName,
        mode: StartMode,
        message: Option<&str>,
        from_bot: Option<&BotName>,
    ) -> Result<CommandOutput, CoreError> {
        // Not queued behind the first: it would start again if that one failed.
        let _starting = Starting::claim(&self.starting, &bot)?;
        let gate = self.gate(&bot);
        let _guard = self.lock_for(&bot, DELIVERY_WAIT).await?;
        // Before the start empties what the last run reported.
        let binding = self.refresh(self.record(&bot)?).await?;
        let provider = self.provider(&binding)?;
        if binding.lifecycle == Lifecycle::Started {
            match provider.observe(&binding).await.reason {
                // An engine that is gone took its agents with it, and the
                // start may bring it back. The provider looks again then.
                StatusReason::NotRunning | StatusReason::Missing | StatusReason::Unavailable => {}
                // The runtime says what is missing, as it does for a bot that was not started.
                StatusReason::Gone => {}
                StatusReason::Ambiguous => return Err(ambiguous(&bot)),
                _ => return Err(running(&bot)),
            }
        }
        let profile = self.profiles.get(&binding.profile).ok_or_else(|| {
            CoreError::new(
                ErrorCode::ProfileUnknown,
                format!("no profile {}", binding.profile),
            )
        })?;
        if let Some(text) = message {
            self.check_size(text)?;
        }
        // What an earlier run left waiting goes first, and from then on a
        // message is taken, to wait for the agent.
        let (cancelled, _starts) = {
            let _intake = gate.intake.lock().await;
            let cancelled = self.cancel_waiting(&bot, CancelReason::BotStopped).await?;
            (cancelled, gate.raise(Flag::Starting))
        };
        // From here a message is in the send log, whatever becomes of it.
        let mut result = self
            .start_running(&bot, binding, &profile, mode, message, from_bot)
            .await;
        match &mut result {
            Ok(CommandOutput::Bot(view) | CommandOutput::StartedWithMessage { bot: view, .. }) => {
                view.cancelled = cancelled;
            }
            // The agent may still come up: what waits stays.
            Err(e) if e.code == ErrorCode::StartTimeout => {}
            Err(_) => {
                let _intake = gate.intake.lock().await;
                // A failure here leaves rows that the worker cancels.
                let _ = self.cancel_waiting(&bot, CancelReason::BotStopped).await;
            }
            Ok(_) => {}
        }
        drop(_starts);
        self.nudge_worker(&bot);
        if let Some(text) = message {
            let sent = match &result {
                Ok(CommandOutput::StartedWithMessage { message, .. }) => message.as_ref(),
                Ok(_) => return result,
                Err(e) => Err(e),
            };
            self.record_send(context, &bot, from_bot, text, sent, Mode::Queue)
                .await;
        }
        result
    }

    /// What `start` does once the message, if any, has passed step 2.
    async fn start_running(
        &self,
        bot: &BotName,
        mut binding: Binding,
        profile: &crate::profile::Profile,
        mode: StartMode,
        message: Option<&str>,
        from_bot: Option<&BotName>,
    ) -> Result<CommandOutput, CoreError> {
        let provider = self.provider(&binding)?;
        if let Some(text) = message {
            provider.check_message(text)?;
        }
        let started = provider.start(&binding, profile, mode).await?;
        binding.agent = started.agent;
        binding.while_working = profile.while_working;
        binding.can_steer = started.can_steer;
        binding.agent_seen = matches!(started.end, StartEnd::Running(_));
        self.gate(bot).memory().new_run();
        binding.lifecycle = Lifecycle::Started;
        match started.end {
            StartEnd::Running(seen) => {
                binding.epoch += 1;
                binding.last_active_at = Some(crate::Timestamp::now_utc());
                self.registry.save(&binding)?;
                let Some(text) = message else {
                    let last_active_at = binding.last_active_at;
                    let waiting = self.waiting_after_start(&binding.bot).await;
                    return Ok(CommandOutput::Bot(BotView {
                        runtime: self.facts(&binding.runtime),
                        volume: self.kept_name(&binding),
                        missing: self.missing(&binding, seen.reason).await,
                        binding,
                        reason: seen.reason,
                        waiting_for: seen.waiting_for,
                        last_active_at,
                        waiting,
                        cancelled: 0,
                    }));
                };
                // Still under the bot's lock, and through the gate of `send`,
                // which is what keeps it from answering a question.
                let message = self.deliver(&binding, text, from_bot).await;
                if let Ok(sent) = &message {
                    binding.last_active_at = Some(sent.at);
                }
                let last_active_at = binding.last_active_at;
                let waiting = self.waiting_after_start(&binding.bot).await;
                let bot = BotView {
                    runtime: self.facts(&binding.runtime),
                    volume: self.kept_name(&binding),
                    missing: self.missing(&binding, seen.reason).await,
                    binding,
                    reason: seen.reason,
                    waiting_for: seen.waiting_for,
                    last_active_at,
                    waiting,
                    cancelled: 0,
                };
                Ok(CommandOutput::StartedWithMessage { bot, message })
            }
            StartEnd::TimedOut(screen) => {
                // Stored all the same: there is a pane, and a session to resume.
                binding.last_active_at = Some(crate::Timestamp::now_utc());
                self.registry.save(&binding)?;
                Err(CoreError::new(
                    ErrorCode::StartTimeout,
                    format!(
                        "{bot} was not ready in time; look at its screen{}",
                        message.map_or("", |_| ". The message was not sent")
                    ),
                )
                .with_detail(screen))
            }
        }
    }

    async fn stop(&self, bot: BotName) -> Result<CommandOutput, CoreError> {
        let gate = self.gate(&bot);
        // A delivery gives way, or ends first.
        let _leaving = gate.leave();
        // The delivery in hand ends first.
        let _guard = self.lock_for(&bot, DELIVERY_WAIT).await?;
        let mut binding = self.refresh(self.record(&bot)?).await?;
        if binding.lifecycle == Lifecycle::Started {
            binding = self.asked(binding, None).await?;
        }
        // No message is taken from here to the new lifecycle.
        let _closing = {
            let _intake = gate.intake.lock().await;
            gate.raise(Flag::Closed)
        };
        // Also for a bot that is stopped or was never started: a failed start
        // or close can leave its pane behind.
        let detail = self.close(&binding).await?;
        // The stop found the conversation itself.
        gate.memory().owed = None;
        let cancelled = self.cancel_waiting(&bot, CancelReason::BotStopped).await?;
        if binding.lifecycle != Lifecycle::Created {
            binding.lifecycle = Lifecycle::Stopped;
            self.registry.save(&binding)?;
        }
        let mut bot = self.view(binding).await?;
        bot.cancelled = cancelled;
        Ok(CommandOutput::Stopped { bot, detail })
    }

    /// A bot that was never started can be handled while its engine is unreachable.
    async fn close(&self, binding: &Binding) -> Result<Option<String>, CoreError> {
        match self.provider(binding)?.stop(binding).await {
            Err(e)
                if binding.lifecycle == Lifecycle::Created
                    && e.code == ErrorCode::EngineUnavailable =>
            {
                Ok(None)
            }
            result => result,
        }
    }

    async fn remove(&self, bot: BotName, force: bool) -> Result<CommandOutput, CoreError> {
        let gate = self.gate(&bot);
        // A delivery gives way, or ends first.
        let _leaving = gate.leave();
        let _guard = self.lock_for(&bot, DELIVERY_WAIT).await?;
        let binding = self.record(&bot)?;
        if binding.lifecycle != Lifecycle::Stopped {
            match self.provider(&binding)?.observe(&binding).await.reason {
                StatusReason::NotRunning | StatusReason::Missing | StatusReason::Gone => {}
                StatusReason::Ambiguous => return Err(ambiguous(&bot)),
                // Removing now could leave an agent nobody knows about.
                StatusReason::Unavailable if binding.lifecycle == Lifecycle::Started => {
                    return Err(unavailable(&bot));
                }
                StatusReason::Unavailable => {}
                _ if !force => return Err(running(&bot)),
                _ => {}
            }
        }
        let _closing = {
            let _intake = gate.intake.lock().await;
            gate.raise(Flag::Closed)
        };
        if let Some(detail) = self.close(&binding).await? {
            return Err(CoreError::new(ErrorCode::EngineFailed, detail));
        }
        // Before the record: a bot of the same name must not get them.
        self.cancel_waiting(&bot, CancelReason::BotRemoved).await?;
        self.registry.remove(&bot)?;
        let note = self.provider(&binding)?.forget(&binding).await;
        Ok(CommandOutput::Removed { left: note })
    }

    async fn interrupt(&self, bot: BotName) -> Result<CommandOutput, CoreError> {
        self.started(&bot)?;
        let _guard = self.lock(&bot).await?;
        let binding = self.started(&bot)?;
        let control = self
            .provider(&binding)?
            .control()
            .ok_or_else(|| unsupported("an interrupt"))?;
        control.interrupt(&binding).await?;
        Ok(CommandOutput::KeysSent)
    }

    // The order of the checks: @ref CORE-4.
    async fn send(
        &self,
        context: &Context,
        bot: BotName,
        text: &str,
        from_bot: Option<&BotName>,
        mode: Option<Mode>,
    ) -> Result<CommandOutput, CoreError> {
        if let Some(queue) = &self.queue {
            let sent = self.send_or_queue(context, queue, bot, text, from_bot, mode);
            return sent.await.map(CommandOutput::Sent);
        }
        self.started(&bot)?;
        self.check_size(text)?;
        // From here the message is in the send log, whatever becomes of it.
        let sent = self.send_gated(&bot, text, from_bot).await;
        self.record_send(context, &bot, from_bot, text, sent.as_ref(), Mode::Queue)
            .await;
        sent.map(CommandOutput::Sent)
    }

    async fn send_gated(
        &self,
        bot: &BotName,
        text: &str,
        from_bot: Option<&BotName>,
    ) -> Result<SendResult, CoreError> {
        let _guard = self.lock(bot).await?;
        // Read again: the bot may have been stopped while waiting.
        let binding = self.started(bot)?;
        self.deliver(&binding, text, from_bot).await
    }

    /// Writes the row of a message whose fate is known (@ref SERVER-6). The log
    /// reports its own failure, and nothing here depends on it.
    async fn record_send(
        &self,
        context: &Context,
        bot: &BotName,
        from_bot: Option<&BotName>,
        text: &str,
        sent: Result<&SendResult, &CoreError>,
        mode: Mode,
    ) {
        let Some(log) = &self.send_log else {
            return;
        };
        let (via, actor) = queued::who(context);
        let (state, error) = match sent {
            Ok(sent) if sent.outcome == SendOutcome::Delivered => (LogState::Delivered, None),
            Ok(_) => (LogState::Uncertain, None),
            Err(e) => (LogState::Failed, Some(e.code.as_str().to_owned())),
        };
        log.record(SendRecord {
            via,
            actor,
            from_bot: from_bot.map(ToString::to_string),
            bot: bot.to_string(),
            text: crate::terminal::clean_text(text).text,
            state,
            error,
            mode,
        })
        .await;
    }

    fn check_size(&self, text: &str) -> Result<(), CoreError> {
        if text.is_empty() {
            return Err(CoreError::new(ErrorCode::InvalidRequest, "empty message"));
        }
        if text.len() > self.max_message {
            return Err(CoreError::new(
                ErrorCode::MessageTooLarge,
                format!("message is over {} bytes", self.max_message),
            ));
        }
        Ok(())
    }

    /// The caller holds the bot's lock.
    async fn deliver(
        &self,
        binding: &Binding,
        text: &str,
        from_bot: Option<&BotName>,
    ) -> Result<SendResult, CoreError> {
        let delivery = self
            .provider(binding)?
            .send(binding, text, from_bot)
            .await?;
        self.gate(&binding.bot).memory().delivered();
        self.delivered(binding.clone(), text, delivery).await
    }

    /// What follows a message that was typed, or may have been.
    async fn delivered(
        &self,
        binding: Binding,
        text: &str,
        delivery: Delivery,
    ) -> Result<SendResult, CoreError> {
        let at = crate::Timestamp::now_utc();
        let binding = match delivery.outcome {
            SendOutcome::Delivered => self.asked(binding, Some(text)).await?,
            _ => binding,
        };
        Ok(self.sent(binding, at, delivery, Mode::Queue))
    }

    /// Notes the delivery, and says what became of it.
    fn sent(
        &self,
        binding: Binding,
        at: crate::Timestamp,
        delivery: Delivery,
        mode: Mode,
    ) -> SendResult {
        self.touch(binding.clone(), at);
        SendResult {
            bot: binding.bot.clone(),
            outcome: delivery.outcome,
            bytes: delivery.bytes,
            removed_chars: delivery.removed_chars,
            at,
            detail: delivery.detail,
            mode,
            queued: None,
        }
    }

    // @ref CORE-5.
    async fn send_keys(
        &self,
        bot: BotName,
        keys: &[Input],
        epoch: Option<u32>,
    ) -> Result<CommandOutput, CoreError> {
        self.started(&bot)?;
        if keys.is_empty() || keys.len() > MAX_KEYS {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                format!("send 1 to {MAX_KEYS} keys"),
            ));
        }
        let mut text = 0;
        for input in keys {
            let typed = match input {
                Input::Key(Key::Char(c) | Key::Alt(c)) => c.is_control(),
                Input::Key(_) => false,
                Input::Text(t) if t.is_empty() => {
                    return Err(CoreError::new(ErrorCode::InvalidKey, "a text is empty"));
                }
                Input::Text(t) => {
                    text += t.chars().count();
                    t.chars().any(char::is_control)
                }
            };
            if typed {
                return Err(CoreError::new(
                    ErrorCode::InvalidKey,
                    "control characters are not keys",
                ));
            }
        }
        if text > MAX_KEY_TEXT {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                format!("send at most {MAX_KEY_TEXT} characters of text"),
            ));
        }
        let _guard = self.lock(&bot).await?;
        let binding = self.started(&bot)?;
        if epoch.is_some_and(|e| e != binding.epoch) {
            return Err(CoreError::new(
                ErrorCode::StaleEpoch,
                format!("{bot} is at epoch {}", binding.epoch),
            ));
        }
        let control = self
            .provider(&binding)?
            .control()
            .ok_or_else(|| unsupported("keys"))?;
        control.send_keys(&binding, keys, binding.epoch).await?;
        self.touch(binding, crate::Timestamp::now_utc());
        Ok(CommandOutput::KeysSent)
    }

    // @ref CORE-5. Not a message: the send gate is not asked.
    async fn resize(&self, bot: BotName, size: PaneSize) -> Result<CommandOutput, CoreError> {
        let (cols, rows) = (PANE_COLS, PANE_ROWS);
        if !cols.contains(&size.cols) || !rows.contains(&size.rows) {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                format!(
                    "cols must be {} to {} and rows {} to {}",
                    cols.start(),
                    cols.end(),
                    rows.start(),
                    rows.end()
                ),
            ));
        }
        // It types nothing, so a send that meets it is not turned away.
        let gate = self.gate(&bot);
        let _guard = gate
            .quiet(LOCK_WAIT)
            .await
            .ok_or_else(|| CoreError::new(ErrorCode::BotBusy, format!("{bot} is busy")))?;
        let binding = self.record(&bot)?;
        if binding.lifecycle != Lifecycle::Started {
            return Err(CoreError::new(
                ErrorCode::BotNotRunning,
                format!("{bot} is not running"),
            ));
        }
        let control = self
            .provider(&binding)?
            .control()
            .ok_or_else(|| unsupported("resize"))?;
        control.resize(&binding, size).await?;
        Ok(CommandOutput::Resized)
    }

    async fn peek(&self, bot: BotName, request: ScreenRequest) -> Result<CommandOutput, CoreError> {
        let binding = self.started(&bot)?;
        if !(1..=MAX_LINES).contains(&request.lines) {
            return Err(CoreError::new(
                ErrorCode::InvalidRequest,
                format!("lines must be 1 to {MAX_LINES}"),
            ));
        }
        let ScreenText { text, size } = self.provider(&binding)?.peek(&binding, &request).await?;
        Ok(CommandOutput::Screen {
            bot,
            text,
            size,
            epoch: binding.epoch,
            at: crate::Timestamp::now_utc(),
        })
    }

    async fn list(
        &self,
        query: Option<String>,
        after: Option<BotName>,
        limit: u8,
    ) -> Result<CommandOutput, CoreError> {
        let limit = match usize::from(limit) {
            0 => PAGE,
            n => n.min(PAGE),
        };
        let mut matching = self.registry.list().into_iter().filter(|b| {
            after.as_ref().is_none_or(|a| b.bot > *a)
                && query.as_deref().is_none_or(|q| b.bot.as_str().contains(q))
        });
        let page: Vec<_> = matching.by_ref().take(limit).collect();
        let next = match (matching.next(), page.last()) {
            (Some(_), Some(last)) => Some(last.bot.clone()),
            _ => None,
        };
        let mut items = Vec::with_capacity(page.len());
        for binding in page {
            items.push(self.view(self.followed(binding).await?).await?);
        }
        Ok(CommandOutput::Bots { items, next })
    }
}

/// The mark of a start under way, removed when it ends in any way.
struct Starting<'a> {
    bots: &'a std::sync::Mutex<HashSet<BotName>>,
    bot: BotName,
}

impl<'a> Starting<'a> {
    fn claim(
        bots: &'a std::sync::Mutex<HashSet<BotName>>,
        bot: &BotName,
    ) -> Result<Self, CoreError> {
        let mut claimed = bots.lock().unwrap_or_else(PoisonError::into_inner);
        if !claimed.insert(bot.clone()) {
            let message = format!("{bot} is already being started");
            return Err(CoreError::new(ErrorCode::BotBusy, message));
        }
        Ok(Self {
            bots,
            bot: bot.clone(),
        })
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        let mut claimed = self.bots.lock().unwrap_or_else(PoisonError::into_inner);
        claimed.remove(&self.bot);
    }
}

fn running(bot: &BotName) -> CoreError {
    CoreError::new(ErrorCode::BotRunning, format!("{bot} is running"))
}

fn ambiguous(bot: &BotName) -> CoreError {
    CoreError::new(
        ErrorCode::BotAmbiguous,
        format!("more than one pane has the label of {bot}"),
    )
}

fn unavailable(bot: &BotName) -> CoreError {
    CoreError::new(
        ErrorCode::EngineUnavailable,
        format!("cannot reach the engine of {bot}"),
    )
}
