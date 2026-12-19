import type { BotInfo, BotStatus } from '@/api/types'

const STATUSES = ['blocked', 'working', 'idle', 'unknown', 'created', 'stopped'] as const
export type KnownStatus = (typeof STATUSES)[number]

/** A status from a newer zuisd is treated as `unknown`; its word is still shown. */
export function knownStatus(status: BotStatus): KnownStatus {
  return (STATUSES as readonly string[]).includes(status) ? (status as KnownStatus) : 'unknown'
}

export const STATUS_DOT: Record<KnownStatus, string> = {
  blocked: 'bg-status-blocked',
  working: 'bg-status-running',
  idle: 'bg-status-standby',
  unknown: 'bg-status-created',
  created: 'bg-status-created',
  stopped: 'bg-muted-fg',
}

export const STATUS_BADGE: Record<KnownStatus, string> = {
  blocked: 'bg-status-blocked/15 text-status-blocked',
  working: 'bg-status-running/15 text-status-running',
  idle: 'bg-status-standby/15 text-status-standby',
  unknown: 'bg-status-created/15 text-status-created',
  created: 'bg-status-created/15 text-status-created',
  stopped: 'bg-muted text-muted-fg',
}

/** Whether there is an agent to show and press keys for. */
export function isRunning(bot: BotInfo): boolean {
  const status = knownStatus(bot.status)
  return status !== 'created' && status !== 'stopped'
}

/** Why a message cannot be sent now; `null` when it can. */
export function sendBlocker(bot: BotInfo): string | null {
  switch (knownStatus(bot.status)) {
    case 'idle':
      return null
    case 'blocked':
      return 'Blocked: answer the question in the Terminal first.'
    case 'working':
      return 'Working: you can send when it is idle.'
    case 'created':
    case 'stopped':
      return 'Start the bot to send messages.'
    case 'unknown':
      return 'zuis cannot tell whether the bot is ready.'
  }
}
