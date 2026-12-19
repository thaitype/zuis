import type { BotInfo } from '@/api/types'
import { knownStatus, STATUS_BADGE, STATUS_DOT } from '@/lib/botState'
import { cn } from '@/lib/utils'

/** The status word as zuisd sent it; the reason is the tooltip. */
export function StatusBadge({ bot, dotOnly = false }: { bot: Pick<BotInfo, 'status' | 'reason'>; dotOnly?: boolean }) {
  const shown = knownStatus(bot.status)
  return (
    <span
      title={bot.reason}
      data-status={shown}
      className={cn(
        'inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-xs font-medium',
        STATUS_BADGE[shown],
        dotOnly && 'gap-0 p-1.5',
      )}
    >
      <span className={cn('h-1.5 w-1.5 rounded-full', STATUS_DOT[shown], shown === 'working' && 'animate-pulse')} />
      <span className={cn(dotOnly && 'sr-only')}>{bot.status}</span>
    </span>
  )
}
