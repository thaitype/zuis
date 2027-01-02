import { Bot, ChevronDown, ChevronRight, Layers, ListEnd, Pencil, Plus, ShieldCheck, SlidersHorizontal } from 'lucide-react'
import { useState } from 'react'
import { NavLink } from 'react-router'
import type { BotInfo } from '@/api/types'
import { useTeams } from '@/api/hooks'
import { Avatar } from '@/components/Avatar'
import { RowStatus } from '@/components/RowStatus'
import { RuntimeMark } from '@/components/RuntimeMark'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { sortBots } from '@/lib/botList'
import { knownStatus } from '@/lib/botState'
import { agentLabel } from '@/lib/labels'
import { runtimeWords } from '@/lib/runtime'
import { readCollapsed, readGrouped, readShowProfile, readShowRuntime, writeCollapsed, writeGrouped, writeShowProfile, writeShowRuntime } from '@/lib/prefs'
import { EmptyBots } from '@/components/EmptyBots'
import { buildItems } from '@/lib/teams'
import { cn } from '@/lib/utils'

/** What the list shows under each name: the profile of the bot, and where it runs. */
interface Lines {
  profile: boolean
  runtime: boolean
}

const waitCount = (n: number) => (n === 1 ? '1 message waits' : `${n} messages wait`)

function BotRow({ bot, lines, nested = false }: { bot: BotInfo; lines: Lines; nested?: boolean }) {
  const under = [lines.profile && bot.profile, lines.runtime && <RuntimeMark key="runtime" bot={bot} />].filter(Boolean)
  // What the lines would say stays in the tooltip, so that a short list loses nothing; the kind of
  // agent is there too, and in the details.
  const title = [bot.status, bot.reason !== bot.status && bot.reason, agentLabel(bot.kind), runtimeWords(bot)].filter(Boolean).join(' · ')
  return (
    <NavLink
      to={`/bots/${bot.name}`}
      data-testid="bot-row"
      data-status={knownStatus(bot.status)}
      title={title}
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
        {under.length > 0 && (
          <span className="flex min-w-0 items-center gap-1 truncate text-[11px] font-normal text-muted-fg">
            {under.map((part, i) => (
              <span key={i} className="inline-flex items-center gap-1">
                {i > 0 && <span aria-hidden="true">·</span>}
                {part}
              </span>
            ))}
          </span>
        )}
      </span>
      {!!bot.waiting && (
        <span title={waitCount(bot.waiting)} className="inline-flex flex-none items-center gap-1 text-[11px] font-medium text-muted-fg tabular-nums">
          <ListEnd className="h-3.5 w-3.5" aria-hidden="true" /> <span aria-hidden="true">{bot.waiting}</span>
          <span className="sr-only">{waitCount(bot.waiting)}</span>
        </span>
      )}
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
  const [showProfile, setShowProfile] = useState(readShowProfile)
  const [showRuntime, setShowRuntime] = useState(readShowRuntime)
  const lines = { profile: showProfile, runtime: showRuntime }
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
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="icon" aria-label="List options" title="List options">
              <SlidersHorizontal className="h-4 w-4" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="min-w-52" aria-label="List options">
            {/* A choice keeps the menu open: several can be changed at once. */}
            <DropdownMenuCheckboxItem
              className="max-md:min-h-11"
              icon={<Layers className="h-4 w-4" />}
              checked={grouped}
              onSelect={(e) => e.preventDefault()}
              onCheckedChange={(on) => {
                setGrouped(on)
                writeGrouped(on)
              }}
            >
              Group by team
            </DropdownMenuCheckboxItem>
            <DropdownMenuCheckboxItem
              className="max-md:min-h-11"
              icon={<Bot className="h-4 w-4" />}
              checked={showProfile}
              onSelect={(e) => e.preventDefault()}
              onCheckedChange={(on) => {
                setShowProfile(on)
                writeShowProfile(on)
              }}
            >
              Show profile
            </DropdownMenuCheckboxItem>
            <DropdownMenuCheckboxItem
              className="max-md:min-h-11"
              icon={<ShieldCheck className="h-4 w-4" />}
              checked={showRuntime}
              onSelect={(e) => e.preventDefault()}
              onCheckedChange={(on) => {
                setShowRuntime(on)
                writeShowRuntime(on)
              }}
            >
              Show runtime
            </DropdownMenuCheckboxItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem className="max-md:min-h-11" onSelect={onManage}>
              <Pencil className="h-4 w-4" aria-hidden="true" />
              Manage teams…
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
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
            <BotRow key={item.bot.name} bot={item.bot} lines={lines} />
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
              {item.open && item.bots.map((bot) => <BotRow key={bot.name} bot={bot} lines={lines} nested />)}
            </div>
          ),
        )}
      </div>
    </div>
  )
}
