import { ApiError } from './client'

export const STALE_TEAMS = 'Someone changed the teams. They are loaded again; please make your changes again.'

const TEXT: Record<string, string> = {
  bot_blocked: 'The bot is blocked. Answer it in the Terminal.',
  bot_working: 'The bot is working. Send when it is idle.',
  bot_not_ready: 'The bot is not ready for a message.',
  bot_not_running: 'The bot is not running.',
  bot_busy: 'The bot is busy. Try again.',
  queue_item_gone: 'That message is being typed, or has left the queue.',
  profile_exists: 'A profile with this name exists.',
  profile_read_only: 'This profile cannot be changed here.',
  profile_in_use: 'A bot still uses this profile.',
  profile_not_found: 'There is no profile with this name.',
  profile_unknown_kind: 'zuisd does not know this kind of agent.',
  unauthenticated: 'The password is wrong, or the session ended.',
  setup_code_invalid:
    'This is not the setup code, or it ended. Get a new one with zuis auth setup-code, or look at what zuisd printed when it started.',
  setup_done: 'The password is set already. Sign in.',
  csrf_failed: 'This page lost its session. Load it again.',
  too_many_attempts: 'Too many tries. Wait a little, then try again.',
  stale_rev: STALE_TEAMS,
  stale_epoch: 'The bot was started again. Look at it before pressing keys.',
}

export function errorText(error: unknown): string {
  if (error instanceof ApiError) return TEXT[error.code] ?? error.message
  return 'zuisd cannot be reached.'
}

/**
 * For a stop of the turn: zuisd's own words, which say why no key was pressed
 * and what to do, where the words of the code alone would say less.
 */
export function interruptErrorText(error: unknown): string {
  return error instanceof ApiError ? error.message : errorText(error)
}
