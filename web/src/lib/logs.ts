import type { components } from '../../../api/schema'

export type LogEntry = components['schemas']['LogEntry']
export type QueuedEntry = components['schemas']['QueuedEntry']
export type SenderKind = 'person' | 'program' | 'bot'

/** What the page asks the server for; the same names as the query of `GET /v1/logs`. */
export interface LogFilters {
  /** Kinds of sender, as the server takes them; empty is every kind. */
  sender: SenderKind[]
  bot: string
  from_bot: string
  state: string
  q: string
}

export const NO_FILTERS: LogFilters = { sender: [], bot: '', from_bot: '', state: '', q: '' }

const KINDS: SenderKind[] = ['person', 'program', 'bot']

export function filtersFromParams(params: URLSearchParams): LogFilters {
  const wanted = (params.get('sender') ?? '').split(',')
  // Kept in one order, so that the same choice is the same address.
  const sender = KINDS.filter((k) => wanted.includes(k))
  return {
    // Every kind is no filter.
    sender: sender.length === KINDS.length ? [] : sender,
    bot: params.get('bot') ?? '',
    from_bot: params.get('from_bot') ?? '',
    state: params.get('state') ?? '',
    q: params.get('q') ?? '',
  }
}

/** The query that the address and the server share. Empty values are left out. */
export function filtersToParams(f: LogFilters): URLSearchParams {
  const params = new URLSearchParams()
  if (f.sender.length) params.set('sender', KINDS.filter((k) => f.sender.includes(k)).join(','))
  for (const key of ['bot', 'from_bot', 'state', 'q'] as const) if (f[key]) params.set(key, f[key])
  return params
}

/** Bot messages only is the shortcut of exactly People and Bots. */
export const isBotOnly = (f: LogFilters): boolean => f.sender.length === 2 && f.sender[0] === 'person' && f.sender[1] === 'bot'

export const BOT_ONLY: SenderKind[] = ['person', 'bot']

/** Any filter that stops the fold. Bot messages only does not. */
export const isFiltering = (f: LogFilters): boolean =>
  !!(f.bot || f.from_bot || f.state || f.q || (f.sender.length && !isBotOnly(f)))

/** How many filters the button counts: the search is not one, the sender is one. */
export const filterCount = (f: LogFilters): number =>
  [f.sender.length > 0 && !isBotOnly(f), f.bot, f.from_bot, f.state].filter(Boolean).length

/** What says who sent a message: a row of the send log, or one that waits. */
export type Sender = Pick<LogEntry, 'via' | 'actor' | 'from_bot'>

export function senderKind(e: Sender): SenderKind {
  if (e.from_bot) return 'bot'
  return e.via === 'client-local' || e.via === 'client-oidc' ? 'program' : 'person'
}

/** Who the row says sent it. */
export function senderName(e: Sender): string {
  if (e.from_bot) return e.from_bot
  if (e.via === 'web-password') return 'Browser'
  if (e.via === 'none') return 'No auth'
  return e.actor ?? 'Unknown'
}

const WAITS = new Map([
  ['permission', 'waits for your permission'],
  ['trust', 'waits for trust'],
  ['sign_in', 'waits for sign-in'],
  ['picker', 'waits for a menu to close'],
  ['draft', 'waits for an empty input box'],
])

/** What a waiting message waits for, as far as its bot was last seen. */
export const waitsWords = (e: Pick<QueuedEntry, 'reason' | 'waiting_for'>): string =>
  WAITS.get(e.waiting_for ?? '') ?? (e.reason === 'working' ? 'waits for the turn to end' : 'waits until the bot is ready')

/** A waiting message as a row: its time is when it was queued, and it has no id of the log. */
export const asRow = (e: QueuedEntry): LogEntry => ({ ...e, id: -e.queue_id, ts: e.queued_at, state: 'queued', error: null })

/** The waiting messages that have no row yet: an answer may be older than the rows held. */
export function stillWaiting(queued: QueuedEntry[], rows: LogEntry[]): QueuedEntry[] {
  const told = new Set(rows.map((r) => r.queue_id))
  return queued.filter((e) => !told.has(e.queue_id))
}

/**
 * How it was sent, where that is not the usual, and how long it waited before it
 * was typed, from one minute on.
 */
export function howSent(e: LogEntry): string[] {
  const out = e.mode === 'steer' || e.mode === 'now' ? [e.mode] : []
  if (e.queued_at && (e.state === 'delivered' || e.state === 'uncertain')) {
    const minutes = Math.floor((Date.parse(e.ts) - Date.parse(e.queued_at)) / 60_000)
    if (minutes >= 60) out.push(`waited ${Math.floor(minutes / 60)} h`)
    else if (minutes >= 1) out.push(`waited ${minutes} min`)
  }
  return out
}

/** Rows are newest first. New ones come in at the front; none is held twice. */
export function addNewer(rows: LogEntry[], ascending: LogEntry[]): LogEntry[] {
  const held = new Set(rows.map((r) => r.id))
  return [...ascending.filter((e) => !held.has(e.id)).reverse(), ...rows]
}

/** Older ones go at the end. */
export function addOlder(rows: LogEntry[], ascending: LogEntry[]): LogEntry[] {
  const held = new Set(rows.map((r) => r.id))
  return [...rows, ...ascending.filter((e) => !held.has(e.id)).reverse()]
}

export type Item =
  | { kind: 'day'; label: string; key: string }
  | { kind: 'row'; entry: LogEntry }
  | { kind: 'fold'; key: string; entries: LogEntry[]; names: string[] }

const dayKey = (iso: string): string => {
  const d = new Date(iso)
  return `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`
}

export function dayLabel(iso: string, now = new Date()): string {
  const d = new Date(iso)
  const midnight = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime()
  const days = Math.round((midnight(now) - midnight(d)) / 86_400_000)
  if (days === 0) return 'Today'
  if (days === 1) return 'Yesterday'
  return d.toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric', year: d.getFullYear() === now.getFullYear() ? undefined : 'numeric' })
}

/**
 * What the list shows: day bands, and, when `fold` is on, a run of bot messages
 * that follow each other as one row. A failed message is never folded.
 * `fold` is false while any filter, or a search, is on.
 */
export function listItems(rows: LogEntry[], fold: boolean, now = new Date()): Item[] {
  const out: Item[] = []
  let day = ''
  let run: LogEntry[] = []
  const flush = () => {
    if (!run.length) return
    const names = [...new Set(run.flatMap((r) => [r.from_bot ?? '', r.bot]))]
    out.push({ kind: 'fold', key: `fold-${run[run.length - 1].id}`, entries: run, names })
    run = []
  }
  for (const entry of rows) {
    const key = dayKey(entry.ts)
    if (key !== day) {
      flush()
      day = key
      out.push({ kind: 'day', label: dayLabel(entry.ts, now), key: `day-${key}` })
    }
    if (fold && entry.state !== 'failed' && senderKind(entry) === 'bot') {
      run.push(entry)
      continue
    }
    flush()
    out.push({ kind: 'row', entry })
  }
  flush()
  return out
}

/** The reader is at the top of the list when it is no more than 4 px from it. */
export const atTop = (scrollTop: number): boolean => scrollTop <= 4
/** More is wanted when less than 40 px is left under the reader. */
export const nearEnd = (scrollTop: number, clientHeight: number, scrollHeight: number): boolean =>
  scrollHeight - scrollTop - clientHeight < 40

/** Rows per page: 50 on a desktop, 30 on a phone. */
export const pageSize = (desktop: boolean): number => (desktop ? 50 : 30)

/**
 * A run is open when it holds a row of a run that was opened, so that it stays
 * open while rows join it at either end. Opened runs are kept as their row ids.
 */
export const isRunOpen = (entries: LogEntry[], opened: ReadonlySet<number>): boolean => entries.some((e) => opened.has(e.id))

/** Opens a run that is shut, and shuts one that is open, whole. */
export function toggleRun(entries: LogEntry[], opened: ReadonlySet<number>): Set<number> {
  const next = new Set(opened)
  const open = isRunOpen(entries, opened)
  for (const e of entries) {
    if (open) next.delete(e.id)
    else next.add(e.id)
  }
  return next
}
