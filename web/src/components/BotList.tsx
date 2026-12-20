import { ChevronDown, ChevronRight, Layers, Plus, Settings2 } from 'lucide-react'
import { useState } from 'react'
import { NavLink } from 'react-router'
import type { BotInfo } from '@/api/types'
import { useTeams } from '@/api/hooks'
import { Avatar } from '@/components/Avatar'
import { RowStatus } from '@/components/RowStatus'
import { Button } from '@/components/ui/button'
import { sortBots } from '@/lib/botList'
import { knownStatus } from '@/lib/botState'
import { agentLabel } from '@/lib/labels'
import { readCollapsed, readGrouped, writeCollapsed, writeGrouped } from '@/lib/prefs'
import { EmptyBots } from '@/components/EmptyBots'
import { buildItems } from '@/lib/teams'
import { cn } from '@/lib/utils'

function BotRow({ bot, nested = false }: { bot: BotInfo; nested?: boolean }) {
  return (
    <NavLink
      to={`/bots/${bot.name}`}
      data-testid="bot-row"
      data-status={knownStatus(bot.status)}
      title={`${bot.status} · ${bot.reason}`}
      className={({ isActive }) =>
        cn(
          'flex min-h-11 items-center gap-2.5 rounded-lg px-2.5',
          nested && 'ml-3.5',
          isActive ? 'bg-selected font-semibold shadow-[inset_3px_0_0_var(--accent)]' : 'font-medium hover:bg-raised',
          knownStatus(bot.status) === 'stopped' && 'opacity-62',
        )
      }
    >
      <Avatar name={bot.name} />
      {/* Under the name, which a narrow list would otherwise cut. */}
      <span className="flex min-w-0 flex-1 flex-col leading-tight">
        <span className="truncate">{bot.name}</span>
        <span className="truncate text-[11px] font-normal text-muted-fg">{agentLabel(bot.kind)}</span>
      </span>
      <RowStatus bot={bot} />
    </NavLink>
  )
}

export function BotList({
  bots,
  loading,
  none,
  onAdd,
  onManage,
}: {
  bots: BotInfo[]
  loading: boolean
  /** There is no bot at all, and the list is the whole screen. */
  none: boolean
  onAdd: () => void
  onManage: () => void
}) {
  const teams = useTeams().data
  const [search, setSearch] = useState('')
  const [grouped, setGrouped] = useState(readGrouped)
  const [collapsed, setCollapsed] = useState(readCollapsed)

  const toggle = (id: string) => {
    const next = new Set(collapsed)
    if (!next.delete(id)) next.add(id)
    setCollapsed(next)
    writeCollapsed(next)
  }

  const items =
    grouped && teams
      ? buildItems(bots, teams, search, collapsed)
      : sortBots(bots, search).map((bot) => ({ kind: 'bot' as const, bot }))

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-1 border-b border-border p-2">
        <input
          type="search"
          aria-label="Search bots"
          placeholder="Search"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          className="h-[34px] min-w-0 flex-1 rounded-md border border-border bg-background px-2.5 text-[13px] placeholder:text-hint-fg"
        />
        <Button
          variant="ghost"
          size="icon"
          aria-label="Group by team"
          aria-pressed={grouped}
          title="Group by team"
          className={cn(grouped && 'text-accent-ink')}
          onClick={() => {
            setGrouped(!grouped)
            writeGrouped(!grouped)
          }}
        >
          <Layers className="h-4 w-4" />
        </Button>
        <Button variant="ghost" size="icon" aria-label="Manage teams" title="Manage teams" onClick={onManage}>
          <Settings2 className="h-4 w-4" />
        </Button>
        <Button size="icon" aria-label="Add bot" title="Add bot" onClick={onAdd}>
          <Plus className="h-4 w-4" />
        </Button>
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto p-1.5">
        {loading && <p className="p-3 text-sm text-muted-fg">Loading…</p>}
        {none && <EmptyBots onAdd={onAdd} />}
        {!loading && !none && items.length === 0 && (
          <p className="p-3 text-sm text-muted-fg">{search ? 'No bot matches.' : 'No bots yet.'}</p>
        )}
        {items.map((item) =>
          item.kind === 'bot' ? (
            <BotRow key={item.bot.name} bot={item.bot} />
          ) : (
            <div key={item.team.id}>
              <button
                type="button"
                aria-expanded={item.open}
                onClick={() => toggle(item.team.id)}
                className="mt-1 flex min-h-9 w-full items-center gap-1.5 rounded-lg px-2 text-left text-[13px] font-semibold hover:bg-raised"
              >
                {item.open ? <ChevronDown className="h-4 w-4" /> : <ChevronRight className="h-4 w-4" />}
                <span className="min-w-0 flex-1 truncate">{item.team.name}</span>
                {!item.open && item.bots.some((b) => b.status === 'blocked') && (
                  <span className="text-xs font-normal text-status-blocked">
                    {item.bots.filter((b) => b.status === 'blocked').length} blocked
                  </span>
                )}
                <span className="text-xs font-normal text-muted-fg">{item.bots.length}</span>
              </button>
              {item.open && item.bots.map((bot) => <BotRow key={bot.name} bot={bot} nested />)}
            </div>
          ),
        )}
      </div>
    </div>
  )
}
