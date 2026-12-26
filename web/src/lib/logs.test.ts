import { describe, expect, it } from 'vitest'
import {
  addNewer,
  addOlder,
  atTop,
  filterCount,
  filtersFromParams,
  filtersToParams,
  isBotOnly,
  isFiltering,
  listItems,
  nearEnd,
  isRunOpen,
  toggleRun,
  NO_FILTERS,
  senderKind,
  type LogEntry,
} from './logs'

const row = (id: number, extra: Partial<LogEntry> = {}): LogEntry => ({
  id,
  ts: '2026-12-25T10:00:00.000000000Z',
  via: 'web-password',
  actor: null,
  from_bot: null,
  bot: 'planner',
  text: `m${id}`,
  state: 'delivered',
  error: null,
  ...extra,
})
const fromBot = (id: number, extra: Partial<LogEntry> = {}) => row(id, { from_bot: 'writer', ...extra })

describe('the filters in the address', () => {
  it('round-trips, and a kind comes out in one order whatever the order given', () => {
    const f = filtersFromParams(new URLSearchParams('sender=bot,person&bot=planner&from_bot=writer&state=failed&q=deploy'))
    expect(f).toEqual({ sender: ['person', 'bot'], bot: 'planner', from_bot: 'writer', state: 'failed', q: 'deploy' })
    expect(filtersToParams(f).toString()).toBe('sender=person%2Cbot&bot=planner&from_bot=writer&state=failed&q=deploy')
  })
  it('drops an unknown kind, and all three kinds are no filter', () => {
    expect(filtersFromParams(new URLSearchParams('sender=robot')).sender).toEqual([])
    expect(filtersFromParams(new URLSearchParams('sender=person,program,bot')).sender).toEqual([])
    expect(filtersToParams(NO_FILTERS).toString()).toBe('')
  })
  it('knows Bot messages only as exactly people and bots', () => {
    expect(isBotOnly({ ...NO_FILTERS, sender: ['person', 'bot'] })).toBe(true)
    expect(isBotOnly({ ...NO_FILTERS, sender: ['bot'] })).toBe(false)
    expect(isBotOnly({ ...NO_FILTERS, sender: ['person', 'program'] })).toBe(false)
    expect(isBotOnly(NO_FILTERS)).toBe(false)
  })
  it('stops the fold for any filter but Bot messages only', () => {
    expect(isFiltering({ ...NO_FILTERS, sender: ['person', 'bot'] })).toBe(false)
    expect(isFiltering({ ...NO_FILTERS, sender: ['bot'] })).toBe(true)
    expect(isFiltering({ ...NO_FILTERS, q: 'x' })).toBe(true)
    expect(isFiltering({ ...NO_FILTERS, state: 'failed' })).toBe(true)
    expect(isFiltering({ ...NO_FILTERS, from_bot: 'a' })).toBe(true)
    expect(isFiltering({ ...NO_FILTERS, bot: 'a' })).toBe(true)
    expect(isFiltering(NO_FILTERS)).toBe(false)
  })
  it('counts the filters of the button, not the search nor the shortcut', () => {
    expect(filterCount({ sender: ['bot'], bot: 'a', from_bot: '', state: 'failed', q: 'x' })).toBe(3)
    expect(filterCount({ ...NO_FILTERS, sender: ['person', 'bot'] })).toBe(0)
  })
})

describe('who sent a row', () => {
  it('is a bot when from_bot is set, a program by a client way, else a person', () => {
    expect(senderKind(fromBot(1, { via: 'client-local' }))).toBe('bot')
    expect(senderKind(row(1, { via: 'client-local' }))).toBe('program')
    expect(senderKind(row(1, { via: 'client-oidc', actor: 'ci' }))).toBe('program')
    expect(senderKind(row(1, { via: 'web-oidc', actor: 'me' }))).toBe('person')
    expect(senderKind(row(1, { via: 'web-password' }))).toBe('person')
    expect(senderKind(row(1, { via: 'none' }))).toBe('person')
  })
})

describe('keeping rows, newest first', () => {
  it('puts new ones in front and holds none twice', () => {
    const held = [row(5), row(4)]
    const next = addNewer(held, [row(5), row(6), row(7)])
    expect(next.map((r) => r.id)).toEqual([7, 6, 5, 4])
  })
  it('puts older ones at the end and holds none twice', () => {
    const held = [row(5), row(4)]
    expect(addOlder(held, [row(2), row(3), row(4)]).map((r) => r.id)).toEqual([5, 4, 3, 2])
  })
})

describe('the list', () => {
  const now = new Date('2026-12-25T12:00:00')
  const at = (id: number, day: string, e: Partial<LogEntry> = {}) => fromBot(id, { ts: `${day}T10:00:00`, ...e })

  it('folds a run of bot messages into one item, and not a failed one', () => {
    const rows = [row(5, { ts: '2026-12-25T10:00:00' }), at(4, '2026-12-25'), at(3, '2026-12-25', { state: 'failed' }), at(2, '2026-12-25'), at(1, '2026-12-25')]
    const items = listItems(rows, true, now)
    expect(items.map((i) => i.kind)).toEqual(['day', 'row', 'fold', 'row', 'fold'])
    const folds = items.filter((i) => i.kind === 'fold')
    expect(folds.map((f) => f.entries.map((e) => e.id))).toEqual([[4], [2, 1]])
  })
  it('names the bots of a fold once each', () => {
    const rows = [at(2, '2026-12-25'), at(1, '2026-12-25', { from_bot: 'qa', bot: 'writer' })]
    const fold = listItems(rows, true, now).find((i) => i.kind === 'fold')
    expect(fold?.kind === 'fold' && fold.names).toEqual(['writer', 'planner', 'qa'])
  })
  it('shows every row when the fold is off', () => {
    const rows = [at(2, '2026-12-25'), at(1, '2026-12-25')]
    expect(listItems(rows, false, now).map((i) => i.kind)).toEqual(['day', 'row', 'row'])
  })
  it('does not fold a message of a person or a program', () => {
    const rows = [row(2, { via: 'client-local' }), row(1)]
    expect(listItems(rows, true, now).map((i) => i.kind)).toEqual(['day', 'row', 'row'])
  })
  it('starts a band at each new day and does not fold across it', () => {
    const rows = [at(2, '2026-12-25'), at(1, '2026-12-24')]
    const items = listItems(rows, true, now)
    expect(items.map((i) => i.kind)).toEqual(['day', 'fold', 'day', 'fold'])
    expect(items.filter((i) => i.kind === 'day').map((d) => d.kind === 'day' && d.label)).toEqual(['Today', 'Yesterday'])
  })
})

describe('where the reader is', () => {
  it('is at the top within 4 px', () => {
    expect(atTop(0)).toBe(true)
    expect(atTop(4)).toBe(true)
    expect(atTop(5)).toBe(false)
  })
  it('wants more with less than 40 px under it', () => {
    expect(nearEnd(960, 500, 1500)).toBe(false)
    expect(nearEnd(961, 500, 1500)).toBe(true)
  })
})

describe('open runs', () => {
  const a = [row(3), row(2)]
  it('is open when it holds a row of an opened run, so it stays open when rows join it', () => {
    const opened = toggleRun(a, new Set())
    expect(isRunOpen(a, opened)).toBe(true)
    expect(isRunOpen([row(4), ...a, row(1)], opened)).toBe(true)
    expect(isRunOpen([row(9), row(8)], opened)).toBe(false)
  })
  it('shuts whole, rows that joined included', () => {
    const opened = toggleRun(a, new Set())
    const grown = [row(4), ...a, row(1)]
    expect(isRunOpen(grown, toggleRun(grown, opened))).toBe(false)
  })
})
