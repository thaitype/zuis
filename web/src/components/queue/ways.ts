// What a click on Send does while a message would not be typed at once, and the
// other ways to send it (@ref CORE-14).
import type { BotInfo } from '@/api/types'
import { knownStatus } from '@/lib/botState'

export type Mode = 'queue' | 'steer' | 'now'

export type Ways = {
  /** What the button itself does: the bot's default, or `queue` where it cannot be steered now. */
  button: 'queue' | 'steer'
  /** The default of the bot, which the menu marks. */
  def: 'queue' | 'steer'
  steerOff: boolean
  /** Why it is off; `grok` is the one reason that takes more than a sentence. */
  steerWhy: 'grok' | 'question' | 'no turn' | null
  /** What Send now does in this state. */
  now: string
}

/** `null` for a ready bot with nothing waiting: it gets a plain Send. */
export function waysOf(bot: BotInfo): Ways | null {
  const status = knownStatus(bot.status)
  if (status === 'idle' && !bot.waiting) return null
  const def = bot.while_working === 'steer' ? 'steer' : 'queue'
  // Only these two are a question, which text typed into it would answer.
  const asked = status === 'blocked' && (bot.waiting_for === 'permission' || bot.waiting_for === 'trust')
  // Typed only into a turn. `null` is not known yet, which is no reason against.
  const steerOff = bot.can_steer === false || status !== 'working'
  return {
    button: def === 'steer' && !steerOff ? 'steer' : 'queue',
    def,
    steerOff,
    steerWhy: bot.can_steer === false && bot.kind === 'grok' ? 'grok' : asked ? 'question' : status !== 'working' ? 'no turn' : null,
    now: asked
      ? 'Waits first in line until the question is answered. Nothing is stopped: that would answer it.'
      : status === 'blocked' || status === 'unknown'
        ? 'Waits first in line. Nothing is stopped.'
        : status === 'idle'
          ? 'Sends this ahead of the queue.'
          : 'Stops the turn, then sends this ahead of the queue.',
  }
}
