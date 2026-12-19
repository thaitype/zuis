import type { BotInfo } from '@/api/types'
import { knownStatus } from '@/lib/botState'

/**
 * As much status as a list row needs: nothing for idle, which is the normal
 * state, nor for stopped, whose whole row is faded. The word is always there
 * for a screen reader.
 */
export function RowStatus({ bot }: { bot: Pick<BotInfo, 'status'> }) {
  const shown = knownStatus(bot.status)
  return (
    <>
      {shown !== 'idle' && shown !== 'stopped' && (
        <span aria-hidden="true" className="row-status flex flex-none items-center gap-1.5">
          <span className="status-dot" />
          {shown === 'blocked' && <span className="status-tag px-[5px] text-[10px] leading-[14px] font-semibold">blocked</span>}
        </span>
      )}
      <span className="sr-only">{bot.status}</span>
    </>
  )
}
