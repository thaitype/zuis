import { Search, SlidersHorizontal, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { BOT_ONLY, filterCount, isBotOnly, isFiltering, NO_FILTERS, type LogFilters, type SenderKind } from '@/lib/logs'
import { cn } from '@/lib/utils'

const KINDS: [SenderKind, string][] = [
  ['person', 'People'],
  ['program', 'Programs'],
  ['bot', 'Bots'],
]

function Switch({ checked, onChange, children, strong }: { checked: boolean; onChange: () => void; children: string; strong?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      onClick={onChange}
      className={cn('group flex h-8 items-center gap-2 text-[12.5px] md:h-7', strong && 'font-semibold')}
    >
      <span className={cn('relative h-[15px] w-[26px] flex-none rounded-lg bg-hint-fg', checked && 'bg-accent')}>
        <span className={cn('absolute top-[2px] left-[2px] h-[11px] w-[11px] rounded-full bg-accent-fg transition-[left]', checked && 'left-[13px]')} />
      </span>
      {children}
    </button>
  )
}

function Select({ label, value, options, onChange }: { label: string; value: string; options: [string, string][]; onChange: (v: string) => void }) {
  return (
    <label className="mt-3 flex flex-col gap-1 text-xs text-muted-fg">
      {label}
      <select
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="h-10 rounded-md border border-border bg-surface px-2 text-sm text-foreground max-md:h-11"
      >
        {options.map(([v, t]) => (
          <option key={v} value={v}>
            {t}
          </option>
        ))}
      </select>
    </label>
  )
}

function Panel({ filters, bots, desktop, onChange, onClose }: { filters: LogFilters; bots: string[]; desktop: boolean; onChange: (f: LogFilters) => void; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    const away = (e: MouseEvent) => {
      const target = e.target as HTMLElement
      // The button of the panel toggles it by itself.
      if (!ref.current?.contains(target) && !target.closest('[data-filter-button]')) onClose()
    }
    document.addEventListener('keydown', key)
    document.addEventListener('mousedown', away)
    return () => {
      document.removeEventListener('keydown', key)
      document.removeEventListener('mousedown', away)
    }
  }, [onClose])

  const held = filters.sender.length ? filters.sender : KINDS.map(([k]) => k)
  const toggle = (k: SenderKind) => {
    const next = held.includes(k) ? held.filter((x) => x !== k) : [...held, k]
    onChange({ ...filters, sender: next.length === 0 || next.length === KINDS.length ? [] : KINDS.map(([x]) => x).filter((x) => next.includes(x)) })
  }
  const names = (current: string): [string, string][] => [
    ['', 'All bots'],
    ...[...new Set([...bots, ...(current ? [current] : [])])].sort().map((n): [string, string] => [n, n]),
  ]
  const body = (
    <div ref={ref} role="dialog" aria-label="Filters">
      <div className="text-xs text-muted-fg">Sender</div>
      <div className="mt-1 flex gap-1.5">
        {KINDS.map(([k, label]) => (
          <button
            key={k}
            type="button"
            aria-pressed={held.includes(k)}
            onClick={() => toggle(k)}
            className={cn(
              'h-9 flex-1 rounded-md border border-border text-[13px] max-md:h-11',
              held.includes(k) ? 'border-accent bg-[color-mix(in_srgb,var(--accent)_12%,var(--surface))] text-accent-ink' : 'text-muted-fg',
            )}
          >
            {label}
          </button>
        ))}
      </div>
      <Select label="To bot" value={filters.bot} options={names(filters.bot)} onChange={(bot) => onChange({ ...filters, bot })} />
      <Select
        label="From bot"
        value={filters.from_bot}
        options={[['', 'Anyone'], ...names(filters.from_bot).slice(1)]}
        onChange={(from_bot) => onChange({ ...filters, from_bot })}
      />
      <Select
        label="State"
        value={filters.state}
        options={[
          ['', 'Any state'],
          ['queued', 'Queued'],
          ['delivered', 'Delivered'],
          ['uncertain', 'Uncertain'],
          ['failed', 'Failed'],
          ['cancelled', 'Cancelled'],
        ]}
        onChange={(state) => onChange({ ...filters, state })}
      />
      <div className="mt-4 flex items-center justify-between">
        <button type="button" className="text-[13px] text-accent-ink underline" onClick={() => onChange({ ...NO_FILTERS, q: filters.q })}>
          Clear filters
        </button>
        <button type="button" onClick={onClose} className="h-9 rounded-md bg-accent px-4 text-[13px] font-medium text-accent-fg max-md:h-11">
          Done
        </button>
      </div>
    </div>
  )
  if (desktop) {
    return <div className="absolute top-14 right-4 z-15 w-[300px] rounded-[10px] border border-border bg-surface p-3.5 shadow-[0_8px_24px_var(--shadow)]">{body}</div>
  }
  return (
    <div className="fixed inset-0 z-50 flex flex-col justify-end bg-scrim">
      <div className="max-h-[80%] overflow-auto rounded-t-2xl bg-surface px-4 pt-2 pb-5">
        <div className="mx-auto mb-2.5 h-1 w-9 rounded-sm bg-border" />
        <b className="text-base">Filter</b>
        <div className="mt-2">{body}</div>
      </div>
    </div>
  )
}

export function Toolbar({
  filters,
  bots,
  desktop,
  fold,
  failed,
  onFilters,
  onSearch,
  onFold,
}: {
  filters: LogFilters
  bots: string[]
  desktop: boolean
  fold: boolean
  /** Failed messages among the rows that are loaded. */
  failed: number
  onFilters: (f: LogFilters) => void
  /** The search, once the typing has stopped. */
  onSearch: (q: string) => void
  onFold: (on: boolean) => void
}) {
  const [panel, setPanel] = useState(false)
  const [typed, setTyped] = useState(filters.q)
  // Another address (Back, a link): the box shows it.
  const [seen, setSeen] = useState(filters.q)
  if (seen !== filters.q) {
    setSeen(filters.q)
    setTyped(filters.q)
  }
  useEffect(() => {
    if (typed === filters.q) return
    const id = setTimeout(() => onSearch(typed), 300)
    return () => clearTimeout(id)
  }, [typed, filters.q, onSearch])

  const count = filterCount(filters)
  const filtering = isFiltering(filters)
  const botOnly = isBotOnly(filters)
  const chips: [string, string, () => void][] = [
    ...(filters.bot ? [['to', `to ${filters.bot}`, () => onFilters({ ...filters, bot: '' })] as [string, string, () => void]] : []),
    ...(filters.from_bot ? [['from', `from ${filters.from_bot}`, () => onFilters({ ...filters, from_bot: '' })] as [string, string, () => void]] : []),
    ...(filters.sender.length && !botOnly ? [['sender', `sender: ${filters.sender.join(', ')}`, () => onFilters({ ...filters, sender: [] })] as [string, string, () => void]] : []),
    ...(filters.state ? [['state', filters.state, () => onFilters({ ...filters, state: '' })] as [string, string, () => void]] : []),
  ]

  return (
    <div className="relative mx-auto w-full max-w-[1056px] flex-none px-4 pt-3 pb-1">
      <div className="mb-2 flex items-center gap-2.5">
        <label className="flex h-10 min-w-0 flex-1 items-center gap-1.5 rounded-[10px] border border-border bg-surface px-2.5 text-hint-fg focus-within:border-ring md:h-9">
          <Search className="h-4 w-4 flex-none" aria-hidden="true" />
          <input
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
            placeholder="Search text…"
            aria-label="Search the text of every message"
            className="w-full bg-transparent text-foreground outline-none"
          />
          {typed && (
            <button type="button" aria-label="Clear search" onClick={() => { setTyped(''); onSearch('') }}>
              <X className="h-4 w-4" />
            </button>
          )}
        </label>
        <button
          type="button"
          data-filter-button
          aria-expanded={panel}
          onClick={() => setPanel(!panel)}
          className={cn(
            'inline-flex h-10 flex-none items-center gap-1.5 rounded-[10px] border border-border bg-surface px-3 text-[13.5px] md:h-9',
            (count > 0 || panel) && 'border-accent bg-[color-mix(in_srgb,var(--accent)_12%,var(--surface))] text-accent-ink',
          )}
        >
          <SlidersHorizontal className="h-4 w-4" aria-hidden="true" />
          <span className="max-md:sr-only">Filter</span>
          {count > 0 && <span> · {count}</span>}
        </button>
      </div>
      <div className="mb-1.5 flex min-h-7 flex-wrap items-center gap-x-4 gap-y-1.5">
        <Switch strong checked={botOnly} onChange={() => onFilters({ ...filters, sender: botOnly ? [] : BOT_ONLY })}>
          Bot messages only
        </Switch>
        {!filtering && (
          <Switch checked={fold} onChange={() => onFold(!fold)}>
            Fold bot-to-bot
          </Switch>
        )}
        {chips.map(([key, label, remove]) => (
          <button
            key={key}
            type="button"
            aria-label={`Remove filter ${label}`}
            onClick={remove}
            className="inline-flex h-[26px] items-center gap-1.5 rounded-[13px] border border-accent bg-[color-mix(in_srgb,var(--accent)_12%,var(--surface))] px-2.5 text-[12.5px] whitespace-nowrap"
          >
            {label} <X className="h-3 w-3" />
          </button>
        ))}
        {failed > 0 && !filters.state && (
          <button type="button" className="h-7 text-[12.5px] text-status-blocked underline" onClick={() => onFilters({ ...filters, state: 'failed' })}>
            {failed} failed
          </button>
        )}
      </div>
      {panel && <Panel filters={filters} bots={bots} desktop={desktop} onChange={onFilters} onClose={() => setPanel(false)} />}
    </div>
  )
}
