import type { BotInfo, BotStatus } from '@/api/types'

const STATUSES = ['blocked', 'working', 'idle', 'unknown', 'created', 'stopped'] as const
export type KnownStatus = (typeof STATUSES)[number]

/** A status from a newer zuisd is treated as `unknown`; its word is still shown. */
export function knownStatus(status: BotStatus): KnownStatus {
  return (STATUSES as readonly string[]).includes(status) ? (status as KnownStatus) : 'unknown'
}

/** Whether there is an agent to show and press keys for. */
export function isRunning(bot: BotInfo): boolean {
  const status = knownStatus(bot.status)
  return status !== 'created' && status !== 'stopped'
}

const WAITS = new Map([
  ['trust', 'trust'],
  ['sign_in', 'sign in'],
  ['permission', 'permission'],
  ['picker', 'menu open'],
  ['draft', 'text in box'],
])

/** What a blocked bot waits for, in the word of its list row. */
export const waitWord = (waitingFor: string | null | undefined): string => WAITS.get(waitingFor ?? '') ?? 'blocked'
