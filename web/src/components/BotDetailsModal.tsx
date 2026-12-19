import { useHealth, useProfiles } from '@/api/hooks'
import type { BotInfo } from '@/api/types'
import { Modal } from '@/components/Modal'
import { agentLabel } from '@/lib/labels'
import { dateTime } from '@/lib/time'

export function BotDetailsModal({ bot, onClose }: { bot: BotInfo; onClose: () => void }) {
  const health = useHealth().data
  const kind = useProfiles().data?.find((p) => p.name === bot.profile)?.kind ?? bot.agent.kind
  const engine = health?.engines.find((e) => e.kind === bot.agent.engine)
  const rows: [string, string][] = [
    ['Status', bot.status],
    ['Reason', bot.reason],
    ['Profile', `${bot.profile} · ${agentLabel(kind)}`],
    ['Home', bot.home],
    ['Created', dateTime(bot.created_at)],
    ['Last active', bot.last_active_at ? dateTime(bot.last_active_at) : '-'],
    ['Machine', health?.machine ?? '-'],
    ['Engine', [bot.agent.engine, engine?.engine_version].filter(Boolean).join(' ') || '-'],
    ['Session', bot.agent_session ?? '-'],
  ]
  return (
    <Modal title={`${bot.name} details`} onClose={onClose}>
      <dl className="grid grid-cols-[7rem_1fr] gap-x-3 gap-y-1.5 text-sm">
        {rows.map(([label, value]) => (
          <div key={label} className="contents">
            <dt className="text-muted-fg">{label}</dt>
            <dd className="min-w-0 break-all">{value}</dd>
          </div>
        ))}
      </dl>
    </Modal>
  )
}
