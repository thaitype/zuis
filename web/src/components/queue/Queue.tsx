import { ChevronDown, ChevronRight, ChevronUp, GripVertical, X } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { Face } from '@/components/logs/LogRow'
import { Confirm } from '@/components/ui/alert-dialog'
import { senderKind, senderName, type Sender } from '@/lib/logs'
import { cn } from '@/lib/utils'

export type Waiting = Sender & {
  id: number
  text: string
  /** When it was queued, RFC 3339. */
  queuedAt: string
  /** Its place as zuisd gives it, 1 is next. None for the one being typed. */
  position: number | null
  /** It is being typed: it cannot be deleted or moved. */
  sending: boolean
}

const ICON_BUTTON = 'inline-flex h-7 w-7 flex-none items-center justify-center rounded-sm text-muted-fg hover:bg-background disabled:opacity-40'

/**
 * What waits for a bot, above the composer (@ref CORE-14). The rows are those
 * given, in their order: a delete or a move only asks, and the list changes
 * when new rows come.
 */
export function Queue({
  rows,
  why,
  onDelete,
  onDeleteAll,
  onMove,
}: {
  rows: Waiting[]
  /** What the first one waits for. */
  why: ReactNode
  onDelete: (id: number) => void
  onDeleteAll: () => void
  /** `before` is the message it goes before, or null for the end. */
  onMove: (id: number, before: number | null) => void
}) {
  const [folded, setFolded] = useState(false)
  const [asking, setAsking] = useState(false)
  const [dragged, setDragged] = useState<number | null>(null)
  const waiting = rows.filter((r) => !r.sending)
  // Nothing left to ask about: the question must not come back with a later message.
  if (asking && !waiting.length) setAsking(false)
  if (!rows.length) return null

  const others = waiting.filter((r) => senderKind(r) !== 'person').length
  const drop = (target: number) => {
    const from = waiting.findIndex((r) => r.id === dragged)
    const to = waiting.findIndex((r) => r.id === target)
    setDragged(null)
    if (from < 0 || to < 0 || from === to) return
    // Downwards it goes behind the row it was dropped on, upwards before it.
    onMove(waiting[from].id, from < to ? (waiting[to + 1]?.id ?? null) : target)
  }

  return (
    <section aria-label="Queue" className="overflow-hidden rounded-xl border border-border bg-surface">
      <div className="flex min-h-10 items-center gap-2 py-1 pr-1.5 pl-2.5 text-[13px]">
        <button type="button" aria-expanded={!folded} className="flex flex-none items-center gap-2" onClick={() => setFolded(!folded)}>
          {folded ? <ChevronRight className="h-4 w-4" /> : <ChevronDown className="h-4 w-4" />}
          <b className="font-semibold">Queue</b>
        </button>
        {/* What waits, as the bot list counts it: not the one being typed. */}
        {waiting.length > 0 && <span className="flex-none text-muted-fg">{waiting.length} waiting</span>}
        <span className="min-w-0 flex-1 truncate text-muted-fg">
          ·{' '}
          {folded && waiting.length > 0 ? (
            <>
              next: {senderName(waiting[0])}, “{waiting[0].text}”
            </>
          ) : (
            why
          )}
        </span>
        {!folded && waiting.length > 1 && (
          <button type="button" className="h-7 flex-none rounded-sm px-2 text-xs text-muted-fg hover:bg-raised" onClick={() => setAsking(true)}>
            Delete all…
          </button>
        )}
      </div>
      {!folded && (
        <ul className="max-h-[226px] overflow-y-auto">
          {rows.map((row) => {
            const at = waiting.indexOf(row)
            return (
              <li
                key={row.id}
                draggable={!row.sending}
                onDragStart={(e) => {
                  // Firefox starts no drag without data.
                  e.dataTransfer?.setData('text/plain', String(row.id))
                  setDragged(row.id)
                }}
                onDragEnd={() => setDragged(null)}
                onDragOver={(e) => {
                  if (dragged !== null && !row.sending) e.preventDefault()
                }}
                onDrop={(e) => {
                  e.preventDefault()
                  drop(row.id)
                }}
                className="group flex min-h-10 items-center gap-2 border-t border-border pr-1.5 pl-1.5 text-[13px] hover:bg-raised"
              >
                <GripVertical aria-hidden="true" className={cn('h-4 w-4 flex-none cursor-grab text-hint-fg', row.sending && 'invisible')} />
                <span className="w-5 flex-none text-right text-xs text-hint-fg tabular-nums">{row.position}</span>
                <Face entry={row} />
                <b className="max-w-[130px] flex-none truncate font-medium">{senderName(row)}</b>
                <span className="min-w-0 flex-1 truncate" title={row.text}>
                  {row.text}
                </span>
                {row.sending ? (
                  <span className="pr-2 text-xs font-medium text-status-working">Sending…</span>
                ) : (
                  <>
                    {/* Always shown where nothing hovers: a touch screen has no drag either. */}
                    <span className="flex opacity-0 group-focus-within:opacity-100 group-hover:opacity-100 [@media(hover:none)]:opacity-100">
                      <button type="button" aria-label="Move up" className={ICON_BUTTON} disabled={at === 0} onClick={() => onMove(row.id, waiting[at - 1].id)}>
                        <ChevronUp className="h-4 w-4" />
                      </button>
                      <button
                        type="button"
                        aria-label="Move down"
                        className={ICON_BUTTON}
                        disabled={at === waiting.length - 1}
                        onClick={() => onMove(row.id, waiting[at + 2]?.id ?? null)}
                      >
                        <ChevronDown className="h-4 w-4" />
                      </button>
                    </span>
                    <span className="text-xs text-hint-fg tabular-nums">{clock(row.queuedAt)}</span>
                    <button type="button" aria-label="Delete" className={ICON_BUTTON} onClick={() => onDelete(row.id)}>
                      <X className="h-4 w-4" />
                    </button>
                  </>
                )}
              </li>
            )
          })}
        </ul>
      )}
      <Confirm
        open={asking}
        title={`Delete all ${waiting.length} waiting messages?`}
        description={`${fromOthers(others)}The bot gets none of the ${waiting.length}. Their text stays in Logs, as cancelled.`}
        action="Delete all"
        danger
        onConfirm={onDeleteAll}
        onClose={() => setAsking(false)}
      />
    </section>
  )
}

const fromOthers = (n: number) => (n === 0 ? '' : n === 1 ? '1 of them is from a bot or a program. ' : `${n} of them are from bots and programs. `)

const clock = (at: string) => new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false })
