import { ChevronDown, ChevronRight, Copy, Cpu, User } from 'lucide-react'
import { Fragment, useState, type KeyboardEvent, type ReactNode } from 'react'
import { Link } from 'react-router'
import { BotMark } from '@/components/BotMark'
import { howSent, senderKind, senderName, type LogEntry, type Sender } from '@/lib/logs'
import { cn } from '@/lib/utils'

const UNCERTAIN = 'zuis could not confirm that the bot got this. It may have it, so it is not sent again. Look in the chat first.'

/** Why a cancelled one was never typed. A removed bot says it beside the word. */
const CANCELLED: Record<string, string> = {
  bot_stopped: 'The bot stopped before this was sent.',
  deleted: 'Deleted from the queue. The bot did not get it.',
}

// 24 hours, so that it is five characters wide in any language.
const time = (iso: string) => new Date(iso).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })
// The same clock as the row, with seconds and the zone, in the browser's own time.
const full = (iso: string) =>
  new Date(iso).toLocaleString(undefined, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
    timeZoneName: 'short',
  })

/** The mark of a sender: a circle for a person or a bot, a rounded square with a chip for a program. */
export function Face({ entry, bot }: { entry?: Sender; bot?: string }) {
  const kind = entry ? senderKind(entry) : 'bot'
  const base = 'inline-flex h-5 w-5 flex-none items-center justify-center text-[10px] font-bold'
  if (kind === 'program') {
    return (
      <span title={`program (${entry?.via})`} className={cn(base, 'rounded-[5px] border border-border bg-raised text-muted-fg')}>
        <Cpu className="h-3 w-3" aria-hidden="true" />
      </span>
    )
  }
  if (kind === 'bot' || bot) {
    const name = bot ?? entry?.from_bot ?? '?'
    return <BotMark name={name} title={entry ? 'bot' : undefined} />
  }
  const name = entry ? senderName(entry) : '?'
  return (
    <span title={`person (${entry?.via})`} className={cn(base, 'rounded-full bg-[color-mix(in_srgb,var(--accent)_22%,var(--surface))] text-accent-ink')}>
      {entry?.via === 'web-password' ? <User className="h-3 w-3" aria-hidden="true" /> : name[0].toUpperCase()}
    </span>
  )
}

function StateWord({ entry, waits }: { entry: LogEntry; waits?: string }) {
  const how = howSent(entry)
  const word = (className: string, parts: ReactNode[], title?: string) => (
    <span title={title} className={cn('text-xs font-medium whitespace-nowrap', className)}>
      {parts.map((part, i) => (
        <Fragment key={i}>
          {i > 0 && ' · '}
          {part}
        </Fragment>
      ))}
    </span>
  )
  switch (entry.state) {
    case 'failed':
      return word('text-status-blocked', ['failed', ...(entry.error ? [<code className="text-[11.5px]">{entry.error}</code>] : []), ...how])
    case 'uncertain':
      return word('text-status-working', ['uncertain', ...how], UNCERTAIN)
    case 'queued':
      return word('text-accent-ink', ['queued', ...how, ...(waits ? [waits] : [])])
    case 'cancelled':
      return word('text-muted-fg', ['cancelled', ...how, ...(entry.error === 'bot_removed' ? ['the bot was removed'] : [])])
    case 'delivered':
      return how.length ? word('text-muted-fg', how) : null
    default:
      // A state of a newer zuisd is said as it is.
      return word('text-muted-fg', [entry.state, ...how])
  }
}

/** One message: two lines, and the whole of it with its details when it is opened. */
export function LogRow({
  entry,
  open,
  fresh,
  waits,
  onToggle,
}: {
  entry: LogEntry
  open: boolean
  fresh: boolean
  /** For one that waits: what for. */
  waits?: string
  onToggle: () => void
}) {
  const [copied, setCopied] = useState(false)
  // A drag across the text selects it; it is not a click on the row.
  const toggle = () => {
    if (window.getSelection()?.toString()) return
    onToggle()
  }
  const key = (e: KeyboardEvent) => {
    if (e.target !== e.currentTarget) return
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault()
      onToggle()
    }
  }
  const kind = senderKind(entry)
  return (
    <div
      role="button"
      tabIndex={0}
      aria-expanded={open}
      data-id={entry.id}
      onClick={toggle}
      onKeyDown={key}
      className={cn(
        'grid grid-cols-[minmax(0,1fr)_auto] gap-x-2 border-b border-border px-3.5 py-2.5 text-sm last:border-b-0 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring md:grid-cols-[46px_minmax(0,1fr)_auto]',
        open ? 'cursor-default bg-surface' : 'cursor-pointer hover:bg-raised/50',
        entry.state === 'failed' && 'shadow-[inset_3px_0_0_var(--status-blocked)]',
        fresh && 'log-fresh',
      )}
    >
      <span
        title={entry.ts}
        className="col-start-2 row-start-1 text-right text-xs leading-[22px] text-hint-fg tabular-nums md:col-start-1 md:text-left"
      >
        {time(entry.ts)}
      </span>
      <span className="col-start-1 row-start-1 flex min-w-0 flex-wrap items-center gap-1.5 leading-[22px] md:col-start-2">
        <Face entry={entry} />
        <b className="font-medium">{senderName(entry)}</b>
        <span className="text-hint-fg" aria-label="to">→</span>
        <Face bot={entry.bot} />
        <b className="font-medium">{entry.bot}</b>
      </span>
      <span className="col-start-1 row-start-2 md:col-start-3 md:row-start-1 md:justify-self-end">
        <StateWord entry={entry} waits={waits} />
      </span>
      <div
        data-testid="log-text"
        className={cn(
          'col-span-full row-start-3 mt-0.5 text-sm leading-[1.7] whitespace-pre-wrap [overflow-wrap:anywhere] md:col-start-2 md:col-span-2 md:row-start-2 md:text-[13.5px]',
          open ? 'max-h-[340px] overflow-y-auto' : 'line-clamp-2',
        )}
      >
        {entry.text}
      </div>
      {open && (
        <div
          className="col-span-full row-start-4 mt-2.5 flex flex-wrap items-center gap-2 text-xs text-muted-fg md:col-start-2 md:col-span-2"
          onClick={(e) => e.stopPropagation()}
        >
          <span>
            {full(entry.ts)} · {kind === 'bot' ? `from bot ${entry.from_bot}` : <code>{entry.via}</code>} · {entry.state}
            {entry.error ? <> (<code>{entry.error}</code>)</> : null}
          </span>
          {entry.state === 'cancelled' && CANCELLED[entry.error ?? ''] && <span>{CANCELLED[entry.error ?? '']}</span>}
          <button
            type="button"
            className="inline-flex h-8 items-center gap-1.5 rounded-md border border-border px-2.5 text-xs hover:bg-raised"
            onClick={() => {
              void navigator.clipboard?.writeText(entry.text)
              setCopied(true)
              setTimeout(() => setCopied(false), 1500)
            }}
          >
            <Copy className="h-3.5 w-3.5" aria-hidden="true" /> {copied ? 'Copied' : 'Copy text'}
          </button>
          {entry.error !== 'bot_removed' && (
            <Link
              to={`/bots/${encodeURIComponent(entry.bot)}`}
              className="inline-flex h-8 items-center rounded-md border border-border px-2.5 text-xs hover:bg-raised"
            >
              Open {entry.bot}
            </Link>
          )}
          {entry.state === 'uncertain' && <span className="text-status-working">{UNCERTAIN}</span>}
        </div>
      )}
    </div>
  )
}

/** A run of messages from bots to bots, as one row. */
export function FoldRow({
  entries,
  names,
  open,
  onToggle,
  children,
}: {
  entries: LogEntry[]
  names: string[]
  open: boolean
  onToggle: () => void
  children: ReactNode
}) {
  const Chevron = open ? ChevronDown : ChevronRight
  return (
    <>
      <button
        type="button"
        data-testid="fold"
        aria-expanded={open}
        onClick={onToggle}
        className="flex min-h-11 w-full items-center gap-2 border-b border-border px-3.5 py-1 text-left text-[12.5px] text-muted-fg hover:bg-raised/50 md:min-h-9"
      >
        <Chevron className="h-3.5 w-3.5 flex-none" aria-hidden="true" />
        <span className="flex flex-none -space-x-1">
          {names.slice(0, 3).map((n) => (
            <Face key={n} bot={n} />
          ))}
        </span>
        <span className="min-w-0 truncate">
          {entries.length} bot-to-bot message{entries.length > 1 ? 's' : ''} · {names.join(', ')}
        </span>
      </button>
      {open && <div className="ml-5 border-b border-l-2 border-b-border border-l-border">{children}</div>}
    </>
  )
}
