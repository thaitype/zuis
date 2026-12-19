import type { BotInfo } from '@/api/types'
import { knownStatus } from '@/lib/botState'

/** The status word as zuisd sent it, with its dot; the reason is the tooltip. */
export function StatusBadge({ bot }: { bot: Pick<BotInfo, 'status' | 'reason'> }) {
  return (
    <span
      title={bot.reason}
      data-status={knownStatus(bot.status)}
      className="status-badge inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-xs font-medium whitespace-nowrap"
    >
      <span className="status-dot" />
      {bot.status}
    </span>
  )
}
