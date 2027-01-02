//! The key that ends a turn, and what zuis clears behind it (@ref CORE-5,
//! @ref CORE-15). The screen is read before every key, whatever the engine's
//! hint says: Escape or Ctrl+C at a question answers it.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::{Instant, sleep};

use super::Core;
use crate::binding::Binding;
use crate::command::CommandOutput;
use crate::error::{CoreError, ErrorCode};
use crate::gate::{CTRL_C_APART, Gate};
use crate::key::Key;
use crate::name::BotName;
use crate::provider::{Composer, Turn};

const CTRL_C: Key = Key::Ctrl('c');
/// How long a plain interrupt looks for the turn to end before it answers.
const SETTLE: Duration = Duration::from_secs(3);
/// Between two looks that must both say that the turn has ended.
const LOOK_GAP: Duration = Duration::from_millis(300);

impl Core {
    pub(super) async fn interrupt(&self, bot: BotName) -> Result<CommandOutput, CoreError> {
        self.started(&bot)?;
        let _guard = self.lock(&bot).await?;
        let binding = self.started(&bot)?;
        let gate = self.gate(&bot);
        let provider = self.provider(&binding)?;
        let keys = provider.turn_keys(&binding)?;
        let mut glance = provider.glance(&binding).await?;
        let apart = gate.memory().ctrl_c_wait(CTRL_C_APART);
        if glance.turn == Turn::Working
            && keys.interrupt == CTRL_C
            && let Some(wait) = apart
        {
            if gate.give_way(sleep(wait)).await.is_none() {
                return Ok(CommandOutput::KeysSent);
            }
            glance = provider.glance(&binding).await?;
        }
        let refuse = |code, why: &str| {
            Err(CoreError::new(
                code,
                format!("{bot}: {why}; no key was pressed"),
            ))
        };
        // Where the key takes a person's text and leaves the turn running
        // (@ref PRN-10), the refusal says what to do.
        let keeps = |code, why: &str| Err(CoreError::new(code, format!("{bot}: {why}")));
        let unread = "its input box cannot be read; no key was pressed. Look at the terminal.";
        match &glance.turn {
            Turn::Working if keys.needs_empty_box && glance.composer == Composer::Text => {
                return keeps(
                    ErrorCode::BotBlocked,
                    "there is text in its input box, and the key would clear it; no key was \
                     pressed. Clear or send the text in the terminal, then interrupt again.",
                );
            }
            Turn::Working if keys.needs_empty_box && glance.composer == Composer::Unreadable => {
                return keeps(ErrorCode::BotBlocked, unread);
            }
            Turn::Unsettled if keys.needs_empty_box && glance.composer == Composer::Unreadable => {
                return keeps(ErrorCode::BotNotReady, unread);
            }
            Turn::Working => {}
            // The key would act on the draft (@ref PRN-3).
            Turn::Ready if glance.composer == Composer::Text => {
                return refuse(
                    ErrorCode::BotBlocked,
                    "its input box holds text that zuis did not put there",
                );
            }
            // The turn has ended. Grok quits on a second Ctrl+C at its composer.
            Turn::Ready => return Ok(CommandOutput::KeysSent),
            Turn::Blocked(why) => return refuse(ErrorCode::BotBlocked, why),
            Turn::NotRunning => {
                return refuse(ErrorCode::BotNotRunning, "the agent is not running");
            }
            Turn::Unsettled => {
                return refuse(ErrorCode::BotNotReady, "it cannot be told what it does");
            }
        }
        if keys.interrupt == CTRL_C {
            gate.memory().typed_ctrl_c();
        }
        provider
            .press(&binding, &glance.session, keys.interrupt)
            .await?;
        // Text that was in the box before the key is somebody's draft, and a box
        // that could not be read may hold one: neither is cleared (@ref PRN-10).
        if let Some(clear) = keys.clear
            && glance.composer == Composer::Empty
        {
            self.clear_what_came_back(&gate, &binding, clear).await;
        }
        Ok(CommandOutput::KeysSent)
    }

    /// After zuis's own interrupt key: once the turn is seen to have ended, what
    /// the key brought back into the box is cleared. It is best done and fails
    /// nothing; a stop or a remove ends it.
    async fn clear_what_came_back(&self, gate: &Arc<Gate>, binding: &Binding, clear: Key) {
        let Ok(provider) = self.provider(binding) else {
            return;
        };
        // A look that fails, or cannot tell, is taken again: the text would
        // stay in the box and hold up all that waits.
        let mut until = Instant::now() + SETTLE;
        let mut ended = false;
        loop {
            if gate.give_way(sleep(LOOK_GAP)).await.is_none() {
                return;
            }
            let Some(looked) = gate.give_way(provider.glance(binding)).await else {
                return;
            };
            match looked.as_ref().map(|glance| &glance.turn) {
                // A question came up, or the agent is gone: no key.
                Ok(Turn::Blocked(_) | Turn::NotRunning) => return,
                Ok(Turn::Ready) if ended => {
                    if looked.is_ok_and(|glance| glance.composer != Composer::Text) {
                        return;
                    }
                    let wait = gate.memory().ctrl_c_wait(CTRL_C_APART);
                    if let Some(wait) = wait {
                        until += wait;
                        if gate.give_way(sleep(wait)).await.is_none() {
                            return;
                        }
                    }
                    // One fresh read right before the key.
                    let Some(fresh) = gate.give_way(provider.glance(binding)).await else {
                        return;
                    };
                    match fresh {
                        Ok(glance) if glance.turn == Turn::Ready => {
                            if glance.composer == Composer::Text {
                                self.press_clear(gate, binding, &glance.session, clear)
                                    .await;
                            }
                            return;
                        }
                        Ok(glance)
                            if matches!(glance.turn, Turn::Blocked(_) | Turn::NotRunning) =>
                        {
                            return;
                        }
                        _ => ended = false,
                    }
                }
                Ok(Turn::Ready) => ended = true,
                _ => ended = false,
            }
            // The turn goes on, as when a line that waited starts to run.
            if !ended && Instant::now() >= until {
                return;
            }
        }
    }

    async fn press_clear(&self, gate: &Gate, binding: &Binding, session: &str, clear: Key) {
        let Ok(provider) = self.provider(binding) else {
            return;
        };
        if clear == CTRL_C {
            gate.memory().typed_ctrl_c();
        }
        if let Err(e) = provider.press(binding, session, clear).await {
            (self.say)(&format!("the box of {}: {}", binding.bot, e.message));
        }
    }
}
