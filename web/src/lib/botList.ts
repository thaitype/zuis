import type { BotInfo } from '@/api/types'
import { knownStatus } from './botState'

export function activeMs(bot: BotInfo): number | null {
  if (!bot.last_active_at) return null
  const ms = Date.parse(bot.last_active_at)
  return Number.isNaN(ms) ? null : ms
}

/** Newest first, none last, then by name. */
export function byActivity(a: { ms: number | null; name: string }, b: { ms: number | null; name: string }): number {
  if (a.ms !== b.ms) {
    if (a.ms === null) return 1
    if (b.ms === null) return -1
    return b.ms - a.ms
  }
  return a.name.localeCompare(b.name)
}

export const matches = (bot: BotInfo, search: string): boolean => bot.name.includes(search.trim().toLowerCase())

export const isBlocked = (bot: BotInfo): boolean => knownStatus(bot.status) === 'blocked'

/** Blocked bots first, then by activity. */
export function sortBots(bots: readonly BotInfo[], search = ''): BotInfo[] {
  return bots
    .filter((bot) => matches(bot, search))
    .sort((a, b) => Number(isBlocked(b)) - Number(isBlocked(a)) || byActivity({ ms: activeMs(a), name: a.name }, { ms: activeMs(b), name: b.name }))
}
