import type { ReactNode } from 'react'
import { useHealth } from '@/api/hooks'
import type { BotInfo } from '@/api/types'
import { Modal } from '@/components/Modal'
import { agentLabel } from '@/lib/labels'
import { runAsText, runtimeName } from '@/lib/runtime'
import { dateTime } from '@/lib/time'

export function BotDetailsModal({ bot, onClose }: { bot: BotInfo; onClose: () => void }) {
  const health = useHealth().data
  const engine = health?.engines.find((e) => e.kind === bot.agent.engine)
  const runAs = runAsText(bot.run_as)
  const rows: [string, ReactNode][] = [
    ['Status', bot.status],
    ['Reason', bot.reason],
    ['Profile', `${bot.profile} · ${agentLabel(bot.kind)}`],
    ['Runtime', runtimeName(bot)],
    [
      'Sandboxed',
      <>
        <span className={bot.sandboxed ? undefined : 'font-medium text-status-working'}>{bot.sandboxed ? 'yes' : 'no'}</span>
        <small className="block text-xs text-muted-fg">
          {bot.sandboxed ? 'Its own container: it sees only its volume.' : 'It shares this machine and the OS user of zuis.'}
        </small>
      </>,
    ],
    [
      'Runs as',
      <>
        {runAs.main}
        {runAs.sub && <small className="block text-xs text-muted-fg">{runAs.sub}</small>}
      </>,
    ],
    ...(bot.volume ? [['Volume', <code className="font-mono text-[13px]">{bot.volume}</code>] as [string, ReactNode]] : []),
    ['Home', bot.home],
    ['Created', dateTime(bot.created_at)],
    ['Last active', bot.last_active_at ? dateTime(bot.last_active_at) : '-'],
    ['Machine', bot.machine],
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
