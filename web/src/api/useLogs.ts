import { useCallback, useEffect, useRef, useState } from 'react'
import { addNewer, addOlder, filtersToParams, type LogEntry, type LogFilters, type QueuedEntry } from '@/lib/logs'
import { ApiError } from './client'
import { useApi } from './context'
import type { LogsQuery } from './types'

export const LOGS_POLL_MS = 10_000
const POLL_LIMIT = 1000
/** How long a row that came in stays lit. */
export const FRESH_MS = 2_400

export interface LogsState {
  phase: 'loading' | 'ready' | 'error'
  /** Newest first. */
  rows: LogEntry[]
  /** Rows that came in while the reader was down the list, newest first. */
  pending: LogEntry[]
  /**
   * The waiting messages as the last read of the newest rows had them, and the
   * most it could have held: zuisd gives no total.
   */
  queued: { entries: QueuedEntry[]; limit: number }
  /** Whether older rows are left on the server. */
  more: boolean
  older: 'idle' | 'loading' | 'error'
  /** The last poll failed. */
  pollFailed: boolean
  /** The log was reset; stays until `dismissReset`. */
  reset: boolean
  /** Ids of rows that just came in. */
  fresh: ReadonlySet<number>
}

const FIRST: LogsState = { phase: 'loading', rows: [], pending: [], queued: { entries: [], limit: 0 }, more: false, older: 'idle', pollFailed: false, reset: false, fresh: new Set() }

/**
 * The send log as the page reads it (@ref SERVER-6): the newest rows first, then a
 * poll with `after` for what comes in, and `before` for older ones. A change of
 * filters starts again.
 */
export function useLogs(filters: LogFilters, limit: number) {
  const api = useApi()
  const query = filtersToParams(filters)
  const key = `${query.toString()}|${limit}`
  const [state, setState] = useState<LogsState>(FIRST)
  // Other filters: nothing held is of the new list.
  const [shown, setShown] = useState(key)
  if (shown !== key) {
    setShown(key)
    setState(FIRST)
  }
  const at = useRef({ epoch: null as string | null, next: null as string | null, run: 0, polling: false, loadingOlder: false, oldest: undefined as number | undefined, more: false })
  const base = useRef<LogsQuery>({})
  base.current = Object.fromEntries(query) as LogsQuery
  const lit = useRef<ReturnType<typeof setTimeout> | null>(null)

  /** The newest rows, from nothing. `reset`: the log changed under the reader. */
  const start = useCallback(
    async (reset: boolean) => {
      const run = ++at.current.run
      at.current.epoch = null
      at.current.loadingOlder = false
      try {
        const page = await api.logs({ ...base.current, before: 'latest', limit })
        if (run !== at.current.run) return
        at.current.epoch = page.epoch
        at.current.next = page.next
        setState({ ...FIRST, phase: 'ready', rows: addOlder([], page.entries), queued: { entries: page.queued ?? [], limit }, more: page.has_more, reset })
      } catch {
        if (run === at.current.run) setState({ ...FIRST, phase: 'error', reset })
      }
    },
    [api, limit],
  )

  useEffect(() => {
    const held = at.current
    void start(false)
    return () => {
      held.run++
    }
    // The filters are in `key`.
  }, [start, key])

  /** From nothing, on the reader's word or because the log changed. */
  const restart = useCallback(
    (reset: boolean) => {
      setState({ ...FIRST, reset })
      void start(reset)
    },
    [start],
  )

  const poll = useCallback(async () => {
    const now = at.current
    if (now.polling || now.epoch === null || now.next === null) return
    now.polling = true
    const run = now.run
    try {
      for (;;) {
        const page = await api.logs({ ...base.current, after: now.next, epoch: now.epoch, limit: POLL_LIMIT })
        if (run !== now.run) return
        // The rows are kept with the cursor that passes them: a later page that
        // fails must not take back what the cursor has left behind.
        now.next = page.next
        // The waiting ones are replaced whole; a poll that fails leaves them.
        setState((s) => ({ ...s, pollFailed: false, pending: addNewer(s.pending, page.entries), queued: { entries: page.queued ?? [], limit: POLL_LIMIT } }))
        if (!page.has_more) break
      }
    } catch (error) {
      if (run !== now.run) return
      // Another log: what is held belongs to the old one.
      if (error instanceof ApiError && error.code === 'logs_reset') restart(true)
      else setState((s) => ({ ...s, pollFailed: true }))
    } finally {
      now.polling = false
    }
  }, [api, restart])

  const ready = state.phase === 'ready'
  useEffect(() => {
    if (!ready) return
    const id = setInterval(() => void poll(), LOGS_POLL_MS)
    return () => clearInterval(id)
  }, [ready, poll])

  /** What came in joins the list; for a moment it is lit. */
  const flush = useCallback(() => {
    setState((s) => {
      if (!s.pending.length) return s
      return { ...s, rows: addNewer(s.rows, [...s.pending].reverse()), pending: [], fresh: new Set(s.pending.map((r) => r.id)) }
    })
    if (lit.current) clearTimeout(lit.current)
    lit.current = setTimeout(() => setState((s) => ({ ...s, fresh: new Set() })), FRESH_MS)
  }, [])
  useEffect(() => () => void (lit.current && clearTimeout(lit.current)), [])

  const loadOlder = useCallback(async () => {
    const now = at.current
    const run = now.run
    if (!now.more || now.oldest === undefined || now.epoch === null || now.loadingOlder) return
    now.loadingOlder = true
    setState((s) => ({ ...s, older: 'loading' }))
    try {
      const page = await api.logs({ ...base.current, before: String(now.oldest), epoch: now.epoch, limit })
      if (run !== now.run) return
      setState((s) => ({ ...s, rows: addOlder(s.rows, page.entries), more: page.has_more, older: 'idle' }))
    } catch (error) {
      if (run !== now.run) return
      if (error instanceof ApiError && error.code === 'logs_reset') restart(true)
      else setState((s) => ({ ...s, older: 'error' }))
    } finally {
      now.loadingOlder = false
    }
  }, [api, limit, restart])
  useEffect(() => {
    at.current.oldest = state.rows.at(-1)?.id
    at.current.more = state.more
  }, [state.rows, state.more])

  return {
    ...state,
    retry: () => restart(false),
    pollNow: () => void poll(),
    flush,
    loadOlder,
    dismissReset: () => setState((s) => ({ ...s, reset: false })),
  }
}
