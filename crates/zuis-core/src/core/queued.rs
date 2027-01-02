//! A send with a queue, the worker that empties it, and the run a message waits
//! in (@ref CORE-14).

use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::time::{Instant, sleep};

use super::{Core, LOCK_WAIT};
use crate::binding::{Binding, Lifecycle};
use crate::command::{Caller, CommandOutput, Context, QueueStamp, QueueView};
use crate::error::{CoreError, ErrorCode};
use crate::gate::{Flag, Gate};
use crate::name::BotName;
use crate::profile::WhileWorking;
use crate::queue::{CancelReason, Mode, NewMessage, Outcome, Queued, SendQueue, Waiting};
use crate::status::{Delivery, Observed, SendOutcome, SendResult, StatusReason};

/// How often a worker looks while messages wait.
const LOOK: Duration = Duration::from_millis(500);
/// How long the agent must be seen gone, in two looks, to end a run.
const GONE: Duration = Duration::from_secs(5);
/// The typings in vain after which a message is given up.
const TRIES: u32 = 3;

/// An engine error of these kinds means that nothing was typed.
fn nothing_typed(error: &CoreError) -> bool {
    matches!(
        error.code,
        ErrorCode::EngineUnavailable | ErrorCode::BotMissing
    )
}

fn gone(reason: StatusReason) -> bool {
    matches!(
        reason,
        StatusReason::NotRunning | StatusReason::Missing | StatusReason::Gone
    )
}

fn agent_there(reason: StatusReason) -> bool {
    matches!(
        reason,
        StatusReason::Ready | StatusReason::Working | StatusReason::Blocked | StatusReason::Unknown
    )
}

fn busy(reason: StatusReason) -> bool {
    matches!(reason, StatusReason::Working | StatusReason::Blocked)
}

impl Core {
    pub(super) fn gate(&self, bot: &BotName) -> Arc<Gate> {
        self.gates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(bot.clone())
            .or_insert_with(|| Arc::new(Gate::since(self.began)))
            .clone()
    }

    /// Gives the queue that a message waits in until its bot is ready. Without
    /// one a message to a bot that is not ready is refused.
    pub fn with_queue(mut self, queue: Arc<dyn SendQueue>) -> Self {
        self.queue = Some(queue);
        self
    }

    /// Where a line for the operator goes.
    pub fn with_say(mut self, say: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.say = Box::new(say);
        self
    }

    /// For a start of the process, before it takes requests: what was being
    /// typed is uncertain, what no bot can take is cancelled, and each bot with
    /// messages gets its worker.
    pub async fn start_queue(self: &Arc<Self>) -> Result<(), CoreError> {
        let Some(queue) = &self.queue else {
            return Ok(());
        };
        // Set once: a second call changes nothing.
        let _ = self.me.set(Arc::downgrade(self));
        queue.recover().await?;
        for bot in queue.bots().await? {
            match self.registry.get(&bot) {
                None => {
                    queue.cancel_all(&bot, CancelReason::BotRemoved).await?;
                }
                Some(binding) if binding.lifecycle != Lifecycle::Started => {
                    queue.cancel_all(&bot, CancelReason::BotStopped).await?;
                }
                Some(_) => self.nudge_worker(&bot),
            }
        }
        Ok(())
    }

    /// Cancels what waits for a bot, and says how many.
    pub(super) async fn cancel_waiting(
        &self,
        bot: &BotName,
        reason: CancelReason,
    ) -> Result<usize, CoreError> {
        match &self.queue {
            Some(queue) => queue.cancel_all(bot, reason).await,
            None => Ok(0),
        }
    }

    fn queue(&self) -> Result<&Arc<dyn SendQueue>, CoreError> {
        self.queue
            .as_ref()
            .ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "there is no queue"))
    }

    pub(super) async fn waiting_count(&self, bot: &BotName) -> Result<usize, CoreError> {
        match &self.queue {
            Some(queue) => {
                let places = queue.places(bot).await?;
                Ok(places.iter().filter(|(_, sending)| !sending).count())
            }
            None => Ok(0),
        }
    }

    /// The count for the answer to a start. The agent runs by then, so a count
    /// that cannot be read fails nothing.
    pub(super) async fn waiting_after_start(&self, bot: &BotName) -> usize {
        self.waiting_count(bot).await.unwrap_or_else(|e| {
            (self.say)(&format!("the queue of {bot}: {}", e.message));
            0
        })
    }

    pub(super) async fn list_queue(&self, bot: BotName) -> Result<CommandOutput, CoreError> {
        let view = self.view(self.record(&bot)?).await?;
        let messages = self.queue()?.list(&bot).await?;
        Ok(CommandOutput::Queue(QueueView {
            bot,
            messages,
            reason: view.reason,
            waiting_for: view.waiting_for,
        }))
    }

    /// The queue without its texts, and what the worker saw: nothing here asks
    /// the agent.
    pub(super) async fn stamp_queue(&self, bot: BotName) -> Result<CommandOutput, CoreError> {
        self.record(&bot)?;
        let places = self.queue()?.places(&bot).await?;
        let seen = self.gate(&bot).memory().seen;
        Ok(CommandOutput::QueueStamp(QueueStamp {
            places,
            reason: seen.map(|seen| seen.reason),
            waiting_for: seen.and_then(|seen| seen.waiting_for),
        }))
    }

    pub(super) async fn delete_queued(
        &self,
        bot: BotName,
        id: Option<i64>,
    ) -> Result<CommandOutput, CoreError> {
        self.record(&bot)?;
        match id {
            Some(id) => {
                if !self.queue()?.delete(&bot, id).await? {
                    return Err(item_gone(id));
                }
            }
            None => {
                self.queue()?
                    .cancel_all(&bot, CancelReason::Deleted)
                    .await?;
            }
        }
        Ok(CommandOutput::QueueChanged)
    }

    pub(super) async fn move_queued(
        &self,
        bot: BotName,
        id: i64,
        before: Option<i64>,
    ) -> Result<CommandOutput, CoreError> {
        self.record(&bot)?;
        if !self.queue()?.move_before(&bot, id, before).await? {
            return Err(item_gone(id));
        }
        self.list_queue(bot).await
    }

    /// Makes sure a worker looks at the bot's queue.
    pub(super) fn nudge_worker(&self, bot: &BotName) {
        let Some(me) = self.me.get() else {
            return;
        };
        let gate = self.gate(bot);
        let start = {
            let mut memory = gate.memory();
            memory.added = true;
            !std::mem::replace(&mut memory.working, true)
        };
        if start {
            tokio::spawn(work(me.clone(), gate, bot.clone()));
        } else {
            gate.nudge.notify_one();
        }
    }

    /// One look of a worker. `false` when nothing is left in the queue.
    async fn look(&self, bot: &BotName) -> Result<bool, CoreError> {
        let Some(queue) = &self.queue else {
            return Ok(false);
        };
        let owed = self.gate(bot).memory().owed.is_some();
        if queue.list(bot).await?.is_empty() && !owed {
            return Ok(false);
        }
        let gate = self.gate(bot);
        // A start, a stop or a delivery is under way: at the next look.
        let Some(_operation) = gate.operation_if_idle(LOCK_WAIT).await else {
            return Ok(true);
        };
        let Some(mut binding) = self.registry.get(bot) else {
            queue.cancel_all(bot, CancelReason::BotRemoved).await?;
            return Ok(false);
        };
        // The message of a Send now is typed by its own send.
        if gate.sends_now() {
            return Ok(true);
        }
        // Only a delivery makes a message `sending`, and it holds the bot until
        // the message has left: this one was lost on the way.
        for lost in queue.list(bot).await?.iter().filter(|m| m.sending) {
            queue.finish(lost.id, Outcome::Uncertain).await?;
        }
        if binding.lifecycle != Lifecycle::Started {
            if !gate.is(Flag::Starting) {
                queue.cancel_all(bot, CancelReason::BotStopped).await?;
            }
            return Ok(true);
        }
        let looked = Instant::now();
        let provider = self.provider(&binding)?;
        let Some(seen) = gate.give_way(provider.observe(&binding)).await else {
            return Ok(true);
        };
        gate.memory().seen = Some(seen);
        if busy(seen.reason) {
            gate.memory().busy(looked);
        }
        if gone(seen.reason) && binding.agent_seen {
            let since = *gate.memory().gone_since.get_or_insert(looked);
            if looked.duration_since(since) >= GONE {
                queue.cancel_all(bot, CancelReason::BotStopped).await?;
                gate.memory().gone_since = None;
            }
            return Ok(true);
        }
        gate.memory().gone_since = None;
        if agent_there(seen.reason) && !binding.agent_seen {
            binding.agent_seen = true;
            self.registry.save(&binding)?;
        }
        if seen.reason != StatusReason::Ready {
            return Ok(true);
        }
        gate.memory().steered = false;
        // Before the next message goes into the new conversation (@ref CORE-14).
        let owed = gate.memory().owed.clone();
        if let Some(sent) = owed {
            self.ask_after(&gate, binding, &sent).await?;
            return Ok(true);
        }
        if !gate.memory().may_type() {
            return Ok(true);
        }
        // The two looks, and the pane, before the message is taken.
        let provider = self.provider(&binding)?;
        let Some(Ok(ready)) = gate.give_way(provider.prepare(&binding)).await else {
            return Ok(true);
        };
        // The last point to give way: a message that is `sending` is typed.
        if gate.is_leaving() {
            return Ok(true);
        }
        let Some(message) = queue.take(bot).await? else {
            return Ok(true);
        };
        self.type_queued(queue, &gate, binding, &ready, message)
            .await?;
        Ok(true)
    }

    /// Types a message that is `sending`, and stores what became of it. The
    /// caller holds the bot.
    pub(super) async fn type_queued(
        &self,
        queue: &Arc<dyn SendQueue>,
        gate: &Gate,
        binding: Binding,
        ready: &crate::provider::Ready,
        message: Queued,
    ) -> Result<Typed, CoreError> {
        let from = message.from_bot.as_deref().map(BotName::new).transpose()?;
        let typed = self
            .provider(&binding)?
            .type_in(&binding, ready, &message.text, from.as_ref())
            .await;
        Ok(match typed {
            Ok(delivery) => {
                gate.memory().delivered();
                gate.memory().failed.remove(&message.id);
                let outcome = match delivery.outcome {
                    SendOutcome::Delivered => Outcome::Delivered,
                    _ => Outcome::Uncertain,
                };
                let delivered = outcome == Outcome::Delivered;
                let typed = delivery.clone();
                // It is typed: nothing that fails from here on makes an error
                // of it, or the sender would send it again.
                let bot = binding.bot.clone();
                // Stored before anything else is asked of the agent. A row that
                // stays `sending` is made uncertain by the worker.
                if let Err(e) = queue.finish(message.id, outcome).await {
                    (self.say)(&format!("the queue of {bot}: {}", e.message));
                }
                let binding = if delivered {
                    let asked = self.ask_after(gate, binding.clone(), &message.text);
                    asked.await.unwrap_or_else(|e| {
                        (self.say)(&format!("the conversation of {bot}: {}", e.message));
                        binding
                    })
                } else {
                    binding
                };
                self.touch(binding.clone(), crate::Timestamp::now_utc());
                Typed::Sent(Box::new((binding, typed)))
            }
            Err(e) if nothing_typed(&e) => {
                let times = {
                    let mut memory = gate.memory();
                    let times = memory.failed.entry(message.id).or_default();
                    *times += 1;
                    *times
                };
                if times < TRIES {
                    queue.put_back(message.id).await?;
                } else {
                    gate.memory().failed.remove(&message.id);
                    let failed = Outcome::Failed(e.code.as_str().to_owned());
                    queue.finish(message.id, failed).await?;
                }
                Typed::Not(e)
            }
            // It may have arrived: never typed again (@ref PRN-5).
            Err(e) => {
                gate.memory().delivered();
                queue.finish(message.id, Outcome::Uncertain).await?;
                Typed::Unclear(e)
            }
        })
    }

    /// Asks the agent which conversation it is in, where the message made that
    /// a question. It gives way to a stop or a remove, and is then still owed.
    pub(super) async fn ask_after(
        &self,
        gate: &Gate,
        binding: Binding,
        sent: &str,
    ) -> Result<Binding, CoreError> {
        if !self.provider(&binding)?.asks_after(&binding, sent) {
            gate.memory().owed = None;
            return Ok(binding);
        }
        gate.memory().owed = Some(sent.to_owned());
        let asked = gate.give_way(self.asked(binding.clone(), Some(sent)));
        match asked.await {
            Some(asked) => {
                gate.memory().owed = None;
                asked
            }
            None => {
                self.nudge_worker(&binding.bot);
                Ok(binding)
            }
        }
    }

    /// A send where there is a queue: typed now to a ready bot with nothing
    /// waiting, and queued otherwise.
    pub(super) async fn send_or_queue(
        &self,
        context: &Context,
        queue: &Arc<dyn SendQueue>,
        bot: BotName,
        text: &str,
        from_bot: Option<&BotName>,
        asked: Option<Mode>,
    ) -> Result<SendResult, CoreError> {
        let gate = self.gate(&bot);
        let binding = self.record(&bot)?;
        let takes = |binding: &Binding| {
            let running = binding.lifecycle == Lifecycle::Started || gate.is(Flag::Starting);
            if running && !gate.is(Flag::Closed) {
                Ok(())
            } else {
                Err(CoreError::new(
                    ErrorCode::BotNotStarted,
                    format!("{bot} is not started"),
                ))
            }
        };
        takes(&binding)?;
        self.check_size(text)?;
        self.provider(&binding)?.check_message(text)?;
        let mode = asked.unwrap_or(match binding.while_working {
            WhileWorking::Queue => Mode::Queue,
            WhileWorking::Steer => Mode::Steer,
        });
        // A Send now goes into the queue first, whatever the bot does.
        let first = if mode == Mode::Now {
            Now::Wait
        } else {
            let message = Outgoing {
                bot: &bot,
                text,
                from_bot,
                mode,
            };
            self.type_now(context, queue, &gate, message).await?
        };
        let first = match first {
            Now::Wait if mode == Mode::Steer => {
                self.steer(context, &gate, &bot, text, from_bot).await?
            }
            first => first,
        };
        match first {
            Now::Typed(sent) => return Ok(*sent),
            Now::Wait => {}
            // Refused if the bot is stopped by it, and queued if that failed.
            Now::GaveWay => {
                gate.left().await;
                let still = self.record(&bot).and_then(|binding| takes(&binding));
                if let Err(error) = still {
                    self.record_send(context, &bot, from_bot, text, Err(&error), mode)
                        .await;
                    return Err(error);
                }
            }
        }
        let starting = gate.is(Flag::Starting);
        // While a bot starts its agent is not there yet, and nothing is refused
        // for that.
        let seen = if starting {
            Observed::from(StatusReason::NotRunning)
        } else {
            self.provider(&binding)?.observe(&binding).await
        };
        // Read again: the try to type it may have seen the agent.
        let binding = self.record(&bot)?;
        let refused = match seen.reason {
            StatusReason::NotRunning if !starting && binding.agent_seen => {
                Some((ErrorCode::BotNotRunning, "the agent is not running"))
            }
            StatusReason::Missing | StatusReason::Gone if !starting && binding.agent_seen => {
                Some((ErrorCode::BotMissing, "the bot's pane is not there"))
            }
            StatusReason::Ambiguous => {
                Some((ErrorCode::BotAmbiguous, "more than one pane has the label"))
            }
            _ => None,
        };
        if let Some((code, why)) = refused {
            let error = CoreError::new(code, format!("{bot}: {why}"));
            self.record_send(context, &bot, from_bot, text, Err(&error), mode)
                .await;
            return Err(error);
        }
        let cleaned = crate::terminal::clean_text(text);
        let (via, actor) = who(context);
        let message = NewMessage {
            bot: bot.clone(),
            text: cleaned.text.clone(),
            via,
            actor,
            from_bot: from_bot.map(ToString::to_string),
            // A steer that cannot be is an ordinary message.
            mode: if mode == Mode::Now {
                Mode::Now
            } else {
                Mode::Queue
            },
        };
        let (added, now) = {
            let _intake = gate.intake.lock().await;
            // Read again: a stop may have come since.
            takes(&self.record(&bot)?)?;
            let added = queue.add(&message).await?;
            // While a bot starts there is nothing to stop: the worker types it.
            let now = if mode == Mode::Now && !starting {
                Some(gate.send_now().await)
            } else {
                None
            };
            (added, now)
        };
        self.nudge_worker(&bot);
        if let Some(mut now) = now {
            let typed = self.run_now(queue, &gate, &bot, added.id, &mut now).await;
            let why = match typed.unwrap_or_else(|e| {
                // The message may still wait, and a sender told of an error
                // would send it again: `left_waiting` looks.
                (self.say)(&format!("a Send now to {bot}: {}", e.message));
                Some(Typed::Not(e))
            }) {
                Some(Typed::Sent(sent)) => {
                    let (binding, mut delivery) = *sent;
                    delivery.removed_chars = cleaned.removed;
                    let at = crate::Timestamp::now_utc();
                    return Ok(self.sent(binding, at, delivery, Mode::Now));
                }
                Some(Typed::Unclear(e)) => return Err(e),
                Some(Typed::Not(e)) => Some(e),
                None => None,
            };
            // `now` is held to here: the worker takes nothing before it is
            // known where the message is.
            return self
                .left_waiting(queue, &gate, &bot, added.id, why, cleaned)
                .await;
        }
        Ok(SendResult {
            bot,
            outcome: SendOutcome::Queued,
            bytes: message.text.len(),
            removed_chars: cleaned.removed,
            at: crate::Timestamp::now_utc(),
            detail: None,
            mode: message.mode,
            queued: Some(Waiting {
                id: added.id,
                position: added.position,
                reason: seen.reason,
                waiting_for: seen.waiting_for,
            }),
        })
    }

    async fn type_now(
        &self,
        context: &Context,
        queue: &Arc<dyn SendQueue>,
        gate: &Arc<Gate>,
        message: Outgoing<'_>,
    ) -> Result<Now, CoreError> {
        let Outgoing {
            bot,
            text,
            from_bot,
            mode,
        } = message;
        if gate.is(Flag::Starting) {
            return Ok(Now::Wait);
        }
        let Some(_operation) = gate.operation_if_idle(LOCK_WAIT).await else {
            return Ok(Now::Wait);
        };
        let mut binding = self.record(bot)?;
        if binding.lifecycle != Lifecycle::Started || !queue.list(bot).await?.is_empty() {
            return Ok(Now::Wait);
        }
        if gate.memory().owed.is_some() || !gate.memory().may_type() {
            return Ok(Now::Wait);
        }
        let looked = Instant::now();
        let provider = self.provider(&binding)?;
        let Some(prepared) = gate.give_way(provider.prepare(&binding)).await else {
            return Ok(Now::GaveWay);
        };
        let there = match &prepared {
            Ok(_) => true,
            Err(e) => matches!(e.code, ErrorCode::BotWorking | ErrorCode::BotBlocked),
        };
        // Also for a start that timed out: from here a gone agent is an end.
        if there && !binding.agent_seen {
            binding.agent_seen = true;
            self.registry.save(&binding)?;
        }
        let ready = match prepared {
            Ok(ready) => {
                gate.memory().steered = false;
                ready
            }
            Err(e) => {
                if matches!(e.code, ErrorCode::BotWorking | ErrorCode::BotBlocked) {
                    gate.memory().busy(looked);
                }
                return Ok(Now::Wait);
            }
        };
        if gate.is_leaving() {
            return Ok(Now::GaveWay);
        }
        let delivery: Delivery = match provider.type_in(&binding, &ready, text, from_bot).await {
            Ok(delivery) => delivery,
            Err(e) if nothing_typed(&e) => return Ok(Now::Wait),
            Err(e) => {
                gate.memory().delivered();
                self.record_send(context, bot, from_bot, text, Err(&e), mode)
                    .await;
                return Err(e);
            }
        };
        gate.memory().delivered();
        let at = crate::Timestamp::now_utc();
        let binding = match delivery.outcome {
            SendOutcome::Delivered => {
                let asked = self.ask_after(gate, binding.clone(), text).await;
                asked.unwrap_or_else(|e| {
                    (self.say)(&format!("the conversation of {bot}: {}", e.message));
                    binding
                })
            }
            _ => binding,
        };
        let sent = self.sent(binding, at, delivery, mode);
        self.record_send(context, bot, from_bot, text, Ok(&sent), mode)
            .await;
        Ok(Now::Typed(Box::new(sent)))
    }

    /// Types a message into the turn under way, past what waits.
    /// [`Now::Wait`] if it cannot be: it then waits as a `queue` message
    /// (@ref CORE-14).
    async fn steer(
        &self,
        context: &Context,
        gate: &Arc<Gate>,
        bot: &BotName,
        text: &str,
        from_bot: Option<&BotName>,
    ) -> Result<Now, CoreError> {
        if gate.is(Flag::Starting) {
            return Ok(Now::Wait);
        }
        // A look of the worker is short: it is waited for.
        let Some(_operation) = gate.operation(LOCK_WAIT).await else {
            return Ok(Now::Wait);
        };
        let binding = self.record(bot)?;
        let provider = self.provider(&binding)?;
        // A message after which the agent has to be asked for its conversation
        // cannot go into a turn.
        if binding.lifecycle != Lifecycle::Started
            || binding.can_steer != Some(true)
            || provider.asks_after(&binding, text)
        {
            return Ok(Now::Wait);
        }
        let Some(prepared) = gate.give_way(provider.prepare_steer(&binding)).await else {
            return Ok(Now::GaveWay);
        };
        let Ok(ready) = prepared else {
            return Ok(Now::Wait);
        };
        if gate.is_leaving() {
            return Ok(Now::GaveWay);
        }
        let delivery = match provider.type_in(&binding, &ready, text, from_bot).await {
            Ok(delivery) => delivery,
            Err(e) if nothing_typed(&e) => return Ok(Now::Wait),
            Err(e) => {
                gate.memory().delivered();
                gate.memory().steered = true;
                self.record_send(context, bot, from_bot, text, Err(&e), Mode::Steer)
                    .await;
                return Err(e);
            }
        };
        gate.memory().delivered();
        gate.memory().steered = true;
        let at = crate::Timestamp::now_utc();
        let sent = self.sent(binding, at, delivery, Mode::Steer);
        self.record_send(context, bot, from_bot, text, Ok(&sent), Mode::Steer)
            .await;
        Ok(Now::Typed(Box::new(sent)))
    }
}

/// What became of a message that was `sending`.
pub(super) enum Typed {
    Sent(Box<(Binding, Delivery)>),
    /// Nothing was typed.
    Not(CoreError),
    /// It may have arrived.
    Unclear(CoreError),
}

/// A message as its sender gave it, with the mode it takes.
struct Outgoing<'a> {
    bot: &'a BotName,
    text: &'a str,
    from_bot: Option<&'a BotName>,
    mode: Mode,
}

/// What became of a send that was to be typed at once.
enum Now {
    Typed(Box<SendResult>),
    /// It has to wait in the queue.
    Wait,
    /// A stop or a remove came first: nothing was typed.
    GaveWay,
}

fn item_gone(id: i64) -> CoreError {
    CoreError::new(
        ErrorCode::QueueItemGone,
        format!("message {id}, or the one to go before, does not wait in the queue"),
    )
}

/// Who a message is from, for the send log.
pub(super) fn who(context: &Context) -> (String, Option<String>) {
    match &context.caller {
        // Nobody proved anything: auth is off (@ref SERVER-5).
        Caller::Local => ("none".to_owned(), None),
        Caller::Client { via, actor } => (via.clone(), actor.clone()),
    }
}

/// The worker of one bot: it looks until the queue is empty. A look runs in a
/// task of its own, so that one that panics does not take the worker with it.
async fn work(core: Weak<Core>, gate: Arc<Gate>, bot: BotName) {
    loop {
        let Some(core) = core.upgrade() else {
            return;
        };
        gate.memory().added = false;
        let look = tokio::spawn({
            let (core, bot) = (core.clone(), bot.clone());
            async move { core.look(&bot).await }
        });
        let failed = match look.await {
            Ok(Ok(true)) => None,
            Ok(Ok(false)) => {
                let mut memory = gate.memory();
                if !memory.added {
                    memory.working = false;
                    return;
                }
                continue;
            }
            Ok(Err(e)) => Some(e.message),
            Err(e) => Some(e.to_string()),
        };
        if let Some(why) = failed {
            core.report(&gate, &bot, &why).await;
        }
        drop(core);
        tokio::select! {
            () = gate.nudge.notified() => {}
            () = sleep(LOOK) => {}
        }
    }
}

impl Core {
    /// Said once for each message at the head, not at every look.
    async fn report(&self, gate: &Gate, bot: &BotName, why: &str) {
        let Some(queue) = &self.queue else {
            return;
        };
        let head = queue.list(bot).await.ok();
        let head = head.and_then(|list| list.first().map(|m| m.id));
        if gate.memory().reported.replace(head) != Some(head) {
            (self.say)(&format!("the queue of {bot}: {why}"));
        }
    }
}
