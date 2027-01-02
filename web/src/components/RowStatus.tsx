import type { BotInfo } from '@/api/types'
import { knownStatus, waitWord } from '@/lib/botState'
import { isGone } from '@/lib/runtime'

/**
 * As much status as a list row needs: nothing for idle, which is the normal
 * state, nor for stopped, whose whole row is faded. The word is always there
 * for a screen reader.
 */
export function RowStatus({ bot }: { bot: Pick<BotInfo, 'status' | 'reason'> & Partial<Pick<BotInfo, 'waiting_for'>> }) {
  const shown = knownStatus(bot.status)
  // Its container or volume is gone: a word in place of the dot, since it will not start.
  if (isGone(bot)) {
    return (
      <>
        <span aria-hidden="true" className="row-status flex flex-none items-center">
          <span className="status-tag px-[5px] text-[10px] leading-[14px] font-semibold">gone</span>
        </span>
        <span className="sr-only">{bot.status}, gone</span>
      </>
    )
  }
  return (
    <>
      {shown !== 'idle' && shown !== 'stopped' && (
        <span aria-hidden="true" className="row-status flex flex-none items-center gap-1.5">
          <span className="status-dot" />
          {shown === 'blocked' && <span className="status-tag px-[5px] text-[10px] leading-[14px] font-semibold">{waitWord(bot.waiting_for)}</span>}
        </span>
      )}
      <span className="sr-only">
        {bot.status}
        {shown === 'blocked' && bot.waiting_for && `, ${waitWord(bot.waiting_for)}`}
      </span>
    </>
  )
}
