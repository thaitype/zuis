import { useAction, useQueue } from '@/api/hooks'
import { errorText } from '@/api/errors'
import type { BotInfo, QueueMessage } from '@/api/types'
import { Queue, type Waiting } from '@/components/queue/Queue'

/**
 * The queue of a bot as zuisd has it (@ref CORE-14). Nothing is changed here
 * before zuisd did: after a refusal the row is as zuisd has it, and it is said.
 */
export function BotQueue({ bot, live, onError }: { bot: BotInfo; live: boolean; onError: (text: string) => void }) {
  const { name } = bot
  const queue = useQueue(name, live).data
  const failed = { onError: (e: unknown) => onError(errorText(e)) }
  const remove = useAction((api, id: number) => api.deleteQueued(name, id))
  const clear = useAction((api) => api.clearQueue(name))
  const move = useAction((api, to: { id: number; before: number | null }) => api.moveQueued(name, to.id, to.before))
  if (!queue) return null
  return (
    <Queue
      rows={queue.messages.map(waiting)}
      why={whyWords(bot, queue.messages)}
      onDelete={(id) => remove.mutate(id, failed)}
      onDeleteAll={() => clear.mutate(undefined, failed)}
      onMove={(id, before) => move.mutate({ id, before }, failed)}
    />
  )
}

const waiting = (m: QueueMessage): Waiting => ({
  id: m.id,
  text: m.text,
  via: m.via,
  actor: m.actor ?? null,
  from_bot: m.from_bot ?? null,
  queuedAt: m.queued_at,
  position: m.position ?? null,
  sending: m.state === 'sending',
})

const UNTIL = new Map([
  ['permission', 'goes when the question is answered'],
  ['trust', 'goes when the folder is trusted'],
  ['sign_in', 'goes after the sign-in'],
  ['picker', 'goes when the menu is closed'],
  ['draft', 'goes when the box is empty'],
])

/**
 * What the first that waits waits for. The bot says it, as for the banner: the
 * queue is read again only when a message comes or goes, and that a row is being
 * typed is all it adds.
 */
function whyWords({ reason, waiting_for }: BotInfo, messages: QueueMessage[]): string {
  if (messages.some((m) => m.state === 'sending')) return 'sending the first one'
  const until = UNTIL.get(waiting_for ?? '')
  if (until) return until
  if (reason === 'working') return 'sends the first when this turn ends'
  // Between one message and the next, a ready bot is looked at once more.
  if (reason === 'ready') return 'sending the first one'
  return 'sends the first when the bot is ready'
}
