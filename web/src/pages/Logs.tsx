import { AlertTriangle, ArrowUp, Info, Loader2, ScrollText, Search } from 'lucide-react'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useSearchParams } from 'react-router'
import { useBots } from '@/api/hooks'
import { useLogs } from '@/api/useLogs'
import { FoldRow, LogRow } from '@/components/logs/LogRow'
import { Toolbar } from '@/components/logs/Toolbar'
import { asRow, atTop, filtersFromParams, filtersToParams, isFiltering, isRunOpen, listItems, nearEnd, NO_FILTERS, pageSize, stillWaiting, toggleRun, waitsWords, type LogFilters } from '@/lib/logs'
import { readFoldLogs, writeFoldLogs } from '@/lib/prefs'
import { useIsDesktop } from '@/lib/useMediaQuery'

const Skeleton = () => (
  <div aria-label="Loading messages" role="status">
    {Array.from({ length: 8 }, (_, i) => (
      <div key={i} className="border-b border-border px-3.5 py-3">
        <div className="h-3 animate-pulse rounded-md bg-raised" style={{ width: `${25 + ((i * 7) % 20)}%` }} />
        <div className="mt-2.5 h-3 animate-pulse rounded-md bg-raised" style={{ width: `${55 + ((i * 9) % 40)}%` }} />
      </div>
    ))}
  </div>
)

const Empty = ({ icon, title, children }: { icon: React.ReactNode; title: string; children?: React.ReactNode }) => (
  <div className="mx-auto my-10 max-w-[340px] p-6 text-center leading-[1.7] text-muted-fg">
    <div className="mx-auto mb-2.5 flex h-10 w-10 items-center justify-center rounded-xl bg-raised text-hint-fg">{icon}</div>
    <b className="mb-0.5 block text-[15px] text-foreground">{title}</b>
    {children}
  </div>
)

const BTN = 'mt-3 inline-flex h-9 items-center rounded-md border border-border px-3 text-[13px] hover:bg-raised'

/** Every message that was sent to a bot, newest first (@ref SERVER-6). */
export function Logs() {
  const [params, setParams] = useSearchParams()
  const filters = useMemo(() => filtersFromParams(params), [params])
  const desktop = useIsDesktop()
  const logs = useLogs(filters, pageSize(desktop))
  const bots = useBots()
  const [fold, setFold] = useState(readFoldLogs)
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set())
  const [folds, setFolds] = useState<ReadonlySet<number>>(new Set())
  const scroller = useRef<HTMLDivElement>(null)
  const [top, setTop] = useState(true)

  const setFilters = useCallback((next: LogFilters) => setParams(filtersToParams(next)), [setParams])
  // A search that goes on replaces the address, so that Back is not a step per word.
  const search = useCallback((q: string) => setParams((now) => filtersToParams({ ...filtersFromParams(now), q }), { replace: true }), [setParams])
  const filtering = isFiltering(filters)
  const items = useMemo(() => listItems(logs.rows, fold && !filtering), [logs.rows, fold, filtering])
  const failed = useMemo(() => logs.rows.filter((r) => r.state === 'failed').length, [logs.rows])
  // Above the newest row, what waits: its fate is not known yet.
  const waiting = useMemo(() => stillWaiting(logs.queued.entries, [...logs.rows, ...logs.pending]), [logs.queued, logs.rows, logs.pending])

  const { loadOlder, flush } = logs
  /** Where the reader is: what is held back comes in at the top. */
  const look = useCallback(() => {
    if (scroller.current) setTop(atTop(scroller.current.scrollTop))
  }, [])
  useEffect(look, [look, logs.rows.length, logs.phase])
  // A read that changes the waiting ones leaves what stands at the top of the
  // view where it is. The rows in view are noted after every render and scroll,
  // so that a click, which reads nothing, scrolls nothing. The browser's own
  // anchoring is off for this, as not every browser has one.
  const inView = useRef<[Element, number][]>([])
  const note = useCallback(() => {
    const el = scroller.current
    const edge = el?.getBoundingClientRect().top ?? 0
    const seen: [Element, number][] = []
    for (const row of el?.querySelectorAll('[data-id]') ?? []) {
      const at = row.getBoundingClientRect()
      // More than one: the first may be gone after the read.
      if (at.bottom > edge) seen.push([row, at.top - edge])
      if (seen.length === 20) break
    }
    inView.current = seen
  }, [])
  // Older rows are the reader's to ask for: by going to the end, or with the button. Never by the
  // page itself (folded rows may not fill the screen, and a log is as long as it is), and not by
  // scrolling after a failure: Retry is there for that.
  const scrolled = useCallback(() => {
    const el = scroller.current
    if (!el) return
    setTop(atTop(el.scrollTop))
    note()
    if (nearEnd(el.scrollTop, el.clientHeight, el.scrollHeight) && logs.older === 'idle') void loadOlder()
  }, [loadOlder, logs.older, note])
  useEffect(() => {
    if (top && logs.pending.length) flush()
  }, [top, logs.pending.length, flush])
  useLayoutEffect(() => {
    const el = scroller.current
    if (!el || atTop(el.scrollTop)) return
    const held = inView.current.find(([row]) => row.isConnected)
    if (held) el.scrollTop += held[0].getBoundingClientRect().top - el.getBoundingClientRect().top - held[1]
  }, [logs.queued])
  // After the one above, which needs what was noted before the change.
  useLayoutEffect(note)

  const toggleFold = (on: boolean) => {
    setFold(on)
    writeFoldLogs(on)
  }
  const flip = <T,>(set: ReadonlySet<T>, v: T): Set<T> => {
    const next = new Set(set)
    if (!next.delete(v)) next.add(v)
    return next
  }
  const row = (entry: (typeof logs.rows)[number], waits?: string) => (
    <LogRow key={entry.id} entry={entry} waits={waits} open={open.has(entry.id)} fresh={logs.fresh.has(entry.id)} onToggle={() => setOpen((s) => flip(s, entry.id))} />
  )
  const band = 'border-b border-border bg-surface px-3.5 py-1 text-xs font-medium text-muted-fg'
  const clear = () => setFilters({ ...NO_FILTERS })

  let body
  if (logs.phase === 'loading') body = <Skeleton />
  else if (logs.phase === 'error') {
    body = (
      <div role="alert">
        <Empty icon={<AlertTriangle className="h-5 w-5 text-status-blocked" />} title="Could not load messages">
          zuisd did not answer. Your filters are kept.
          <br />
          <button type="button" className={BTN} onClick={logs.retry}>
            Retry
          </button>
        </Empty>
      </div>
    )
  } else if (!logs.rows.length && !waiting.length) {
    body = filtering || filters.sender.length || filters.q ? (
      <Empty icon={<Search className="h-5 w-5" />} title="No messages match">
        Searched the whole log.
        <br />
        <button type="button" className={BTN} onClick={clear}>
          Clear filters
        </button>
      </Empty>
    ) : (
      <Empty icon={<ScrollText className="h-5 w-5" />} title="No messages yet">
        Every message sent to a bot, by a person, a program or another bot, shows here.
      </Empty>
    )
  } else {
    body = (
      <>
        <div className="overflow-hidden rounded-[10px] border border-border bg-surface/40" data-testid="log-list">
          {waiting.length > 0 && (
            <div role="group" aria-label="Waiting now">
              <div className={band}>
                Waiting now · {waiting.length}
                {logs.queued.entries.length >= logs.queued.limit && '+'}
              </div>
              {waiting.map((entry) => row(asRow(entry), waitsWords(entry)))}
            </div>
          )}
          {items.map((item) => {
            if (item.kind === 'day') {
              return (
                <div key={item.key} className={band}>
                  {item.label}
                </div>
              )
            }
            if (item.kind === 'row') return row(item.entry)
            return (
              <FoldRow key={item.key} entries={item.entries} names={item.names} open={isRunOpen(item.entries, folds)} onToggle={() => setFolds((s) => toggleRun(item.entries, s))}>
                {item.entries.map((entry) => row(entry))}
              </FoldRow>
            )
          })}
        </div>
        {/* With no row there is nothing to say about older ones. */}
        {logs.rows.length > 0 && (
          <div className="flex min-h-[60px] items-center justify-center gap-2.5 text-[12.5px] text-hint-fg">
            {logs.older === 'loading' ? (
              <>
                <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
                <span>Loading older messages…</span>
              </>
            ) : logs.older === 'error' ? (
              <>
                <span className="text-status-blocked">Could not load older messages.</span>
                <button type="button" className="h-8 rounded-md border border-border px-3 hover:bg-raised" onClick={() => void logs.loadOlder()}>
                  Retry
                </button>
              </>
            ) : logs.more ? (
              <>
                <span>Showing the last {logs.rows.length} messages</span>
                <button type="button" className="h-8 rounded-md border border-border px-3 hover:bg-raised" onClick={() => void logs.loadOlder()}>
                  Load older
                </button>
              </>
            ) : (
              <span>Showing all {logs.rows.length} messages · start of the log</span>
            )}
          </div>
        )}
      </>
    )
  }

  const alert = 'mx-auto mb-2 flex w-[calc(100%-32px)] max-w-[1024px] flex-none items-start gap-2 rounded-lg px-3.5 py-[7px] text-[13px] leading-[1.6]'
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <Toolbar
        filters={filters}
        bots={(bots.data ?? []).map((b) => b.name)}
        desktop={desktop}
        fold={fold}
        failed={failed}
        onFilters={setFilters}
        onSearch={search}
        onFold={toggleFold}
      />
      {logs.reset && (
        <div role="status" className={`${alert} bg-[color-mix(in_srgb,var(--status-created)_14%,var(--background))]`}>
          <Info className="mt-1 h-4 w-4 flex-none text-status-created" aria-hidden="true" />
          <span>The send log on zuisd was reset. The list starts again from its newest messages.</span>
          <span className="flex-1" />
          <button type="button" className="font-semibold underline" onClick={logs.dismissReset}>
            OK
          </button>
        </div>
      )}
      {logs.pollFailed && logs.phase === 'ready' && (
        <div role="alert" className={`${alert} bg-[color-mix(in_srgb,var(--status-blocked)_14%,var(--background))] text-status-blocked`}>
          <AlertTriangle className="mt-1 h-4 w-4 flex-none" aria-hidden="true" />
          <span>Can't reach zuisd. Trying again every 10 s. New messages may be missing.</span>
          <span className="flex-1" />
          <button type="button" className="font-semibold underline" onClick={logs.pollNow}>
            Retry now
          </button>
        </div>
      )}
      <div className="relative min-h-0 flex-1">
        <div ref={scroller} onScroll={scrolled} data-testid="log-scroll" className="h-full overflow-y-auto [overflow-anchor:none]">
          <div className="mx-auto w-full max-w-[1056px] px-4 pb-4">{body}</div>
        </div>
        {logs.pending.length > 0 && !top && (
          <button
            type="button"
            onClick={() => {
              if (scroller.current) scroller.current.scrollTop = 0
              flush()
            }}
            className="absolute top-2.5 left-1/2 z-5 flex h-8 -translate-x-1/2 items-center gap-1.5 rounded-2xl bg-accent px-3.5 text-[13px] font-semibold text-accent-fg shadow-[0_4px_14px_var(--shadow)]"
          >
            <ArrowUp className="h-4 w-4" aria-hidden="true" />
            {logs.pending.length} new message{logs.pending.length > 1 ? 's' : ''}
          </button>
        )}
      </div>
    </div>
  )
}
