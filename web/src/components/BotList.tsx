import { ChevronDown, ChevronRight, Layers, Plus, Settings2 } from 'lucide-react'
import { useState } from 'react'
import { NavLink } from 'react-router'
import type { BotInfo } from '@/api/types'
import { useTeams } from '@/api/hooks'
import { Avatar } from '@/components/Avatar'
import { ManageTeamsDialog } from '@/components/ManageTeamsDialog'
import { StatusBadge } from '@/components/StatusBadge'
import { Button } from '@/components/ui/button'
import { sortBots } from '@/lib/botList'
import { readCollapsed, readGrouped, writeCollapsed, writeGrouped } from '@/lib/prefs'
import { EmptyBots } from '@/components/EmptyBots'
import { buildItems } from '@/lib/teams'
import { cn } from '@/lib/utils'

function BotRow({ bot, nested = false }: { bot: BotInfo; nested?: boolean }) {
  return (
    <NavLink
      to={`/bots/${bot.name}`}
      data-testid="bot-row"
      className={({ isActive }) =>
        cn('flex min-h-12 items-center gap-2.5 rounded-lg px-2.5 py-1.5 hover:bg-muted', nested && 'ml-4', isActive && 'bg-muted')
      }
    >
      <Avatar name={bot.name} />
      <span className="min-w-0 flex-1 truncate text-sm font-medium">{bot.name}</span>
      <StatusBadge bot={bot} />
    </NavLink>
  )
}

export function BotList({
  bots,
  loading,
  none,
  onAdd,
}: {
  bots: BotInfo[]
  loading: boolean
  /** There is no bot at all, and the list is the whole screen. */
  none: boolean
  onAdd: () => void
}) {
  const teams = useTeams().data
  const [search, setSearch] = useState('')
  const [grouped, setGrouped] = useState(readGrouped)
  const [collapsed, setCollapsed] = useState(readCollapsed)
  const [managing, setManaging] = useState(false)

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
          placeholder="Search bots"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          className="h-9 min-w-0 flex-1 rounded border border-border bg-background px-2 text-sm"
        />
        <Button
          variant="ghost"
          size="icon"
          aria-label="Group by team"
          aria-pressed={grouped}
          title="Group by team"
          className={cn(grouped && 'text-accent')}
          onClick={() => {
            setGrouped(!grouped)
            writeGrouped(!grouped)
          }}
        >
          <Layers className="h-4 w-4" />
        </Button>
        <Button variant="ghost" size="icon" aria-label="Manage teams" title="Manage teams" onClick={() => setManaging(true)}>
          <Settings2 className="h-4 w-4" />
        </Button>
        <Button size="icon" aria-label="Add bot" title="Add bot" onClick={onAdd}>
          <Plus className="h-4 w-4" />
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-1.5">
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
                className="flex min-h-10 w-full items-center gap-2 rounded-lg px-2.5 text-left text-sm font-semibold hover:bg-muted"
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
      {managing && teams && <ManageTeamsDialog doc={teams} bots={bots} onClose={() => setManaging(false)} />}
    </div>
  )
}
