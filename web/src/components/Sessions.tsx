import type { SessionInfo } from '@/api/pending'
import { shortRelativeTime } from '@/lib/time'
import { cn } from '@/lib/utils'

/** The sessions of one bot; picking one that is not active asks for it. */
export function SessionList({ sessions, onPick }: { sessions: SessionInfo[]; onPick: (session: SessionInfo) => void }) {
  if (sessions.length === 0) return <p className="p-2 text-sm italic text-muted-fg">No sessions yet.</p>
  return (
    <ul className="flex flex-col gap-0.5">
      {sessions.map((s) => (
        <li key={s.id}>
          <button
            type="button"
            title={s.id}
            aria-current={s.is_active ? 'true' : undefined}
            onClick={() => !s.is_active && onPick(s)}
            className={cn(
              'flex min-h-11 w-full items-center justify-between gap-3 rounded-md px-3 py-2 text-left text-sm hover:bg-muted',
              s.is_active && 'bg-muted',
            )}
          >
            <span className="flex min-w-0 items-center gap-2">
              {s.is_active && <span className="text-[10px] uppercase tracking-wide text-accent">active</span>}
              <span className="truncate">{s.name}</span>
            </span>
            <span className="shrink-0 text-xs text-muted-fg">{shortRelativeTime(s.last_activity)}</span>
          </button>
        </li>
      ))}
    </ul>
  )
}
