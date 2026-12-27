import type { DisplayItem } from '@/lib/displayItems'
import type { Turn } from '@/api/types'

/** The bot name rule of @ref CORE-2. */
const BOT_MESSAGE = /^<sender>([a-z][a-z0-9-]{0,31})<\/sender>\n([\s\S]*)$/

/**
 * A message that zuisd typed for another bot starts with its tag and a newline (@ref CORE-4).
 * zuisd escapes a tag typed by a person, so that one does not match and stays the person's.
 */
export function parseBotMessage(text: string | null | undefined): { bot: string; body: string } | null {
  const found = BOT_MESSAGE.exec(text ?? '')
  return found ? { bot: found[1], body: found[2] } : null
}

export interface BotBubble {
  key: string
  turn: Turn
  body: string
}

export type ChatItem = DisplayItem | { kind: 'botrun'; key: string; bot: string; bubbles: BotBubble[] }

/**
 * Turns from the same bot with nothing between them become one run. A run is broken by any
 * other item, also a tool group, and by a message from another bot.
 */
export function groupBotRuns(items: readonly DisplayItem[]): ChatItem[] {
  const out: ChatItem[] = []
  for (const item of items) {
    const parsed = item.kind === 'turn' && item.turn.role === 'human' ? parseBotMessage(item.turn.text) : null
    if (item.kind !== 'turn' || !parsed) {
      out.push(item)
      continue
    }
    const bubble = { key: item.key, turn: item.turn, body: parsed.body }
    const last = out[out.length - 1]
    if (last?.kind === 'botrun' && last.bot === parsed.bot) last.bubbles.push(bubble)
    else out.push({ kind: 'botrun', key: item.key, bot: parsed.bot, bubbles: [bubble] })
  }
  return out
}
