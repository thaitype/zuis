//! Send now: the turn under way is stopped and one message is typed
//! (@ref CORE-14). The message waits in the queue all along, so that whatever
//! cannot be done leaves it there, first in line.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::{Instant, sleep, timeout};

use super::Core;
use super::interrupt::{AfterKey, Again, CTRL_C, LOOK_GAP};
use super::queued::Typed;
use crate::binding::Lifecycle;
use crate::error::{CoreError, ErrorCode};
use crate::gate::{CTRL_C_APART, Gate, SendNow};
use crate::name::BotName;
use crate::provider::{Composer, Turn};
use crate::queue::{SendQueue, Waiting};
use crate::status::{SendOutcome, SendResult};
use crate::terminal::Cleaned;

/// For the Sends now before this one and the bot together. The message is
/// stored by then, so a wait that runs out is no error.
const TURN_WAIT: Duration = Duration::from_secs(15);
/// From the first interrupt key until the bot is ready.
const READY_WAIT: Duration = Duration::from_secs(10);
/// A bot still working this long after the key has a line that runs on its own
/// (@ref CLAUDE-4, @ref GROK-3).
const RUNS_ON_CLAUDE: Duration = Duration::from_secs(1);
const RUNS_ON_GROK: Duration = Duration::from_secs(2);

impl Core {
    /// Whether the message waits first, with nothing being typed.
    pub(super) async fn is_next(&self, queue: &Arc<dyn SendQueue>, bot: &BotName, id: i64) -> bool {
        let places = queue.places(bot).await;
        places.is_ok_and(|places| places.first() == Some(&(id, false)))
    }

    /// Types the waiting message `id` at once if that can be done, interrupting
    /// the turn under way. `None`: it was not typed. Everything before the
    /// typing gives way to a stop or a remove.
    pub(super) async fn run_now(
        &self,
        queue: &Arc<dyn SendQueue>,
        gate: &Arc<Gate>,
        bot: &BotName,
        id: i64,
        now: &mut SendNow,
    ) -> Result<Option<Typed>, CoreError> {
        let held = timeout(TURN_WAIT, async {
            now.come().await;
            gate.operation(TURN_WAIT).await
        });
        let Some(Ok(Some(_operation))) = gate.give_way(held).await else {
            return Ok(None);
        };
        let Some(binding) = self.registry.get(bot) else {
            return Ok(None);
        };
        if binding.lifecycle != Lifecycle::Started || !self.is_next(queue, bot, id).await {
            return Ok(None);
        }
        let provider = self.provider(&binding)?;
        let keys = provider.turn_keys(&binding)?;
        // Taken before the looks below, which forget it at a ready bot.
        let steered = gate.memory().steered;
        loop {
            let looked = Instant::now();
            let Some(Ok(glance)) = gate.give_way(provider.glance(&binding)).await else {
                return Ok(None);
            };
            match glance.turn {
                Turn::Ready if glance.composer != Composer::Text => {
                    gate.memory().steered = false;
                    // The gap holds here too: until the bot is seen working, or
                    // it is over.
                    if gate.memory().may_type() {
                        break;
                    }
                    if gate.give_way(sleep(LOOK_GAP)).await.is_none() {
                        return Ok(None);
                    }
                }
                // Where the key takes a person's text and leaves the turn
                // running, the message waits (@ref PRN-10).
                Turn::Working if keys.needs_empty_box && glance.composer != Composer::Empty => {
                    return Ok(None);
                }
                Turn::Working => {
                    gate.memory().busy(looked);
                    let apart = gate.memory().ctrl_c_wait(CTRL_C_APART);
                    if keys.interrupt == CTRL_C
                        && let Some(wait) = apart
                    {
                        // Then the screen is read again.
                        if gate.give_way(sleep(wait)).await.is_none() {
                            return Ok(None);
                        }
                        continue;
                    }
                    if gate.is_leaving() || !self.is_next(queue, bot, id).await {
                        return Ok(None);
                    }
                    if keys.interrupt == CTRL_C {
                        gate.memory().typed_ctrl_c();
                    }
                    let pressed = provider.press(&binding, &glance.session, keys.interrupt);
                    if pressed.await.is_err() {
                        return Ok(None);
                    }
                    let again = steered.then(|| Again {
                        key: keys.interrupt,
                        after: if keys.interrupt == CTRL_C {
                            RUNS_ON_GROK
                        } else {
                            RUNS_ON_CLAUDE
                        },
                        queue,
                        id,
                    });
                    let after = AfterKey {
                        gate,
                        binding: &binding,
                        clear: keys.clear,
                        may_clear: glance.composer == Composer::Empty,
                        patience: READY_WAIT,
                        again,
                    };
                    if !self.after_key(after).await {
                        return Ok(None);
                    }
                    // The turn with the steered line is over.
                    gate.memory().steered = false;
                    break;
                }
                // A question, a draft, or a screen that cannot be told: no key.
                _ => return Ok(None),
            }
        }
        // A message that started a conversation still has its question to ask.
        let owed = gate.memory().owed.clone();
        let binding = match owed {
            Some(sent) => self.ask_after(gate, binding, &sent).await?,
            None => binding,
        };
        if gate.memory().owed.is_some() {
            return Ok(None);
        }
        let provider = self.provider(&binding)?;
        let Some(Ok(ready)) = gate.give_way(provider.prepare(&binding)).await else {
            return Ok(None);
        };
        // The last point to give way: a message that is `sending` is typed.
        if gate.is_leaving() || !self.is_next(queue, bot, id).await {
            return Ok(None);
        }
        let Some(message) = queue.take(bot).await? else {
            return Ok(None);
        };
        // Moved to the head between the look and the take: it is the worker's.
        if message.id != id {
            queue.put_back(message.id).await?;
            return Ok(None);
        }
        let typed = self.type_queued(queue, gate, binding, &ready, message);
        typed.await.map(Some)
    }

    /// The answer to a Send now that typed nothing: where its message is. The
    /// bot is not held.
    pub(super) async fn left_waiting(
        &self,
        queue: &Arc<dyn SendQueue>,
        gate: &Gate,
        bot: &BotName,
        id: i64,
        why: Option<CoreError>,
        cleaned: Cleaned,
    ) -> Result<SendResult, CoreError> {
        // A stop or a remove ends what waits: answered once it is done.
        gate.left().await;
        let places = queue.places(bot).await?;
        let waiting = places.iter().filter(|(_, sending)| !sending);
        let Some(place) = waiting.map(|(id, _)| *id).position(|other| other == id) else {
            if let Some(error) = why {
                return Err(error);
            }
            let cancelled = |code| {
                let text = format!("{bot}: the message was cancelled");
                Err(CoreError::new(code, text))
            };
            return match self.registry.get(bot) {
                None => cancelled(ErrorCode::BotNotFound),
                Some(binding) if binding.lifecycle != Lifecycle::Started => {
                    cancelled(ErrorCode::BotNotStarted)
                }
                Some(_) => Err(CoreError::new(
                    ErrorCode::QueueItemGone,
                    format!("{bot}: the message was deleted before it was typed"),
                )),
            };
        };
        let binding = self.record(bot)?;
        let seen = self.provider(&binding)?.observe(&binding).await;
        Ok(SendResult {
            bot: bot.clone(),
            outcome: SendOutcome::Queued,
            bytes: cleaned.text.len(),
            removed_chars: cleaned.removed,
            at: crate::Timestamp::now_utc(),
            detail: None,
            mode: crate::queue::Mode::Now,
            queued: Some(Waiting {
                id,
                position: i64::try_from(place + 1).unwrap_or(i64::MAX),
                reason: seen.reason,
                waiting_for: seen.waiting_for,
            }),
        })
    }
}
