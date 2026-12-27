import { read, readFlag, write, writeFlag } from './storage'

const LAST = 'zuis-bots-last'
export const readLastBot = (): string | null => read(LAST)
export const writeLastBot = (name: string | null): void => write(LAST, name)

const GROUPED = 'zuis-bots-group-by-team'
export const readGrouped = (): boolean => readFlag(GROUPED, true)
export const writeGrouped = (value: boolean): void => writeFlag(GROUPED, value)

const SHOW_PROFILE = 'zuis-bots-show-profile'
/** The kind of agent under each name in the list. Off unless asked. */
export const readShowProfile = (): boolean => readFlag(SHOW_PROFILE, false)
export const writeShowProfile = (value: boolean): void => writeFlag(SHOW_PROFILE, value)

const SHOW_RUNTIME = 'zuis-bots-show-runtime'
/** The runtime under each name in the list. Off unless asked. */
export const readShowRuntime = (): boolean => readFlag(SHOW_RUNTIME, false)
export const writeShowRuntime = (value: boolean): void => writeFlag(SHOW_RUNTIME, value)

const SESSIONS = 'zuis-bots-sessions-open'
export const readSessionsOpen = (): boolean => readFlag(SESSIONS, false)
export const writeSessionsOpen = (value: boolean): void => writeFlag(SESSIONS, value)

const COLLAPSED = 'zuis-bots-teams-collapsed'
export function readCollapsed(): Set<string> {
  try {
    const value: unknown = JSON.parse(read(COLLAPSED) ?? '[]')
    return new Set(Array.isArray(value) ? value.filter((id): id is string => typeof id === 'string') : [])
  } catch {
    return new Set()
  }
}
export const writeCollapsed = (ids: ReadonlySet<string>): void => write(COLLAPSED, JSON.stringify([...ids]))

const FOLD_LOGS = 'zuis-logs-fold-bot-to-bot'
export const readFoldLogs = (): boolean => readFlag(FOLD_LOGS, true)
export const writeFoldLogs = (value: boolean): void => writeFlag(FOLD_LOGS, value)
