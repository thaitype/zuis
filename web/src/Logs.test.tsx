import { QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, useLocation } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createQueries } from '@/api/session'
import { LOGS_POLL_MS } from '@/api/useLogs'
import type { LogEntry } from '@/lib/logs'
import { createMock } from '@/mock/server'
import { App } from './App'

let desktop = true
beforeEach(() => {
  desktop = true
  window.matchMedia = (query: string) =>
    ({ matches: query.includes('768') && desktop, media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  // The page has no layout here: a screen of 500 px over a list of 5000.
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(500)
  vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(5000)
  // Only the poll is made to run by hand.
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] })
})
afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
})

const sleep = (ms: number) => new Promise((ok) => setTimeout(ok, ms))
const stamp = (minutesAgo: number) => new Date(Date.now() - minutesAgo * 60_000).toISOString()
const entry = (id: number, extra: Partial<LogEntry> = {}): LogEntry => ({
  id,
  ts: stamp(500 - id),
  via: 'web-password',
  actor: null,
  from_bot: null,
  bot: 'planner',
  text: `message ${id}`,
  state: 'delivered',
  error: null,
  ...extra,
})
const ledger = (n: number) => Array.from({ length: n }, (_, i) => entry(i + 1))

function Where() {
  const at = useLocation()
  return <output data-testid="where">{at.pathname + at.search}</output>
}

function open(rows: LogEntry[], path = '/logs') {
  const mock = createMock({ delay: 0, logs: rows })
  const client = createQueries()
  client.setDefaultOptions({ queries: { retry: false } })
  render(
    <ApiContext.Provider value={createApi(mock.fetch, 'http://zuis.test', EVERYTHING)}>
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[path]}>
          <App />
          <Where />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  return mock
}
const logCalls = (mock: ReturnType<typeof createMock>) => mock.calls.filter((c) => c.includes('/v1/logs'))
const texts = () => within(screen.getByTestId('log-list')).queryAllByTestId('log-text').map((e) => e.textContent)
const tick = () => vi.advanceTimersByTimeAsync(LOGS_POLL_MS)
const scrollTo = (top: number) => {
  const el = screen.getByTestId('log-scroll')
  el.scrollTop = top
  fireEvent.scroll(el)
}

describe('reading the log', () => {
  it('asks for the newest rows and shows them newest first', async () => {
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    expect(logCalls(mock)[0]).toBe('GET /v1/logs?before=latest&limit=50')
    expect(texts()).toEqual(['message 3', 'message 2', 'message 1'])
    expect(screen.getByText('Showing all 3 messages · start of the log')).toBeTruthy()
  })

  it('asks for 30 rows on a phone', async () => {
    desktop = false
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    expect(logCalls(mock)[0]).toBe('GET /v1/logs?before=latest&limit=30')
  })

  it('polls with after and the epoch every 10 s, and a new row comes in at the top', async () => {
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    mock.addLog({ bot: 'planner', text: 'message 4' })
    await tick()
    await screen.findByText('message 4')
    expect(logCalls(mock).at(-1)).toBe('GET /v1/logs?after=3&epoch=epoch-1&limit=1000')
    expect(texts()).toEqual(['message 4', 'message 3', 'message 2', 'message 1'])
    // The cursor moved on: nothing comes twice.
    await tick()
    expect(logCalls(mock).at(-1)).toBe('GET /v1/logs?after=4&epoch=epoch-1&limit=1000')
    expect(texts()).toEqual(['message 4', 'message 3', 'message 2', 'message 1'])
  })

  it('holds new rows back while the reader is down the list, and brings them with the button', async () => {
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    scrollTo(300)
    mock.addLog({ bot: 'planner', text: 'message 4' })
    mock.addLog({ bot: 'planner', text: 'message 5' })
    await tick()
    const button = await screen.findByRole('button', { name: '2 new messages' })
    expect(texts()).toEqual(['message 3', 'message 2', 'message 1'])
    fireEvent.click(button)
    await screen.findByText('message 5')
    expect(texts()).toEqual(['message 5', 'message 4', 'message 3', 'message 2', 'message 1'])
    expect(screen.queryByRole('button', { name: /new message/ })).toBeNull()
  })

  it('brings held rows in by itself when the reader gets back to the top', async () => {
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    scrollTo(300)
    mock.addLog({ bot: 'planner', text: 'message 4' })
    await tick()
    await screen.findByRole('button', { name: '1 new message' })
    scrollTo(4)
    await screen.findByText('message 4')
    expect(screen.queryByRole('button', { name: /new message/ })).toBeNull()
  })

  it('keeps the rows and says so when a poll fails, and the notice goes when it works again', async () => {
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    mock.failLogs(502)
    await tick()
    expect(await screen.findByText(/Can't reach zuisd/)).toBeTruthy()
    expect(texts()).toEqual(['message 3', 'message 2', 'message 1'])
    mock.failLogs(null)
    mock.addLog({ bot: 'planner', text: 'message 4' })
    await tick()
    await screen.findByText('message 4')
    expect(screen.queryByText(/Can't reach zuisd/)).toBeNull()
  })

  it('starts again with the new epoch when the log was reset, keeps the filters, and says so until OK', async () => {
    const mock = open(ledger(3), '/logs?bot=planner')
    await screen.findByText('message 3')
    mock.resetLogs([entry(1, { text: 'fresh start' })])
    await tick()
    await screen.findByText('fresh start')
    expect(texts()).toEqual(['fresh start'])
    expect(screen.getByText(/send log on zuisd was reset/)).toBeTruthy()
    const last = logCalls(mock).at(-1)
    expect(last).toBe('GET /v1/logs?bot=planner&before=latest&limit=50')
    expect(screen.getByTestId('where').textContent).toBe('/logs?bot=planner')
    // The next poll holds the new epoch.
    await tick()
    expect(logCalls(mock).at(-1)).toBe('GET /v1/logs?bot=planner&after=1&epoch=epoch-2&limit=1000')
    fireEvent.click(screen.getByRole('button', { name: 'OK' }))
    expect(screen.queryByText(/send log on zuisd was reset/)).toBeNull()
  })
})

describe('older rows', () => {
  it('are asked for by the oldest id when the reader is within 40 px of the end, and not before', async () => {
    const mock = open(ledger(120))
    await screen.findByText('message 120')
    scrollTo(0)
    expect(logCalls(mock)).toHaveLength(1)
    expect(screen.getByText('Showing the last 50 messages')).toBeTruthy()
    scrollTo(4459)
    expect(logCalls(mock)).toHaveLength(1)
    scrollTo(4461)
    await screen.findByText('message 70')
    expect(logCalls(mock)[1]).toBe('GET /v1/logs?before=71&epoch=epoch-1&limit=50')
    expect(texts()).toHaveLength(100)
    expect(new Set(texts()).size).toBe(100)
  })

  it('are not asked for when the log has no more, at the end of the list or not', async () => {
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    scrollTo(4500)
    await sleep(50)
    expect(logCalls(mock)).toHaveLength(1)
  })

  it('can be asked for with the button, and a failure puts Retry there', async () => {
    const mock = open(ledger(120))
    await screen.findByText('message 120')
    mock.failLogs(500)
    fireEvent.click(screen.getByRole('button', { name: 'Load older' }))
    await screen.findByText('Could not load older messages.')
    expect(texts()).toHaveLength(50)
    mock.failLogs(null)
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await screen.findByText('message 70')
    expect(texts()).toHaveLength(100)
  })
})

describe('what the page does not do by itself', () => {
  const botRow = (id: number) => entry(id, { from_bot: 'writer', via: 'client-local', ts: new Date().toISOString() })

  it('does not read the whole log when folded rows do not fill the screen', async () => {
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(500)
    const mock = open(Array.from({ length: 1000 }, (_, i) => botRow(i + 1)))
    await screen.findByTestId('fold')
    await sleep(500)
    expect(logCalls(mock)).toHaveLength(1)
    // The button is the way when the list cannot be scrolled.
    fireEvent.click(screen.getByRole('button', { name: 'Load older' }))
    await screen.findByText(/^100 bot-to-bot/)
    await sleep(200)
    expect(logCalls(mock)).toHaveLength(2)
  })

  it('does not try a failed older load again by itself, not by scrolling either; Retry does', async () => {
    const mock = open(ledger(120))
    await screen.findByText('message 120')
    mock.failLogs(500)
    scrollTo(4461)
    await screen.findByText('Could not load older messages.')
    expect(logCalls(mock)).toHaveLength(2)
    scrollTo(4470)
    await sleep(300)
    expect(logCalls(mock)).toHaveLength(2)
    mock.failLogs(null)
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await screen.findByText('message 70')
    expect(logCalls(mock)).toHaveLength(3)
  })

  it('keeps an open run open when older rows join it', async () => {
    const mock = open(Array.from({ length: 120 }, (_, i) => botRow(i + 1)))
    fireEvent.click(await screen.findByTestId('fold'))
    expect(screen.getByTestId('fold').getAttribute('aria-expanded')).toBe('true')
    fireEvent.click(screen.getByRole('button', { name: 'Load older' }))
    await waitFor(() => expect(logCalls(mock)).toHaveLength(2))
    await screen.findByText(/^100 bot-to-bot/)
    expect(screen.getByTestId('fold').getAttribute('aria-expanded')).toBe('true')
    // It closes with a click, whole.
    fireEvent.click(screen.getByTestId('fold'))
    expect(screen.getByTestId('fold').getAttribute('aria-expanded')).toBe('false')
  })

  it('keeps an open run open when new rows join it', async () => {
    const mock = open(Array.from({ length: 3 }, (_, i) => botRow(i + 1)))
    fireEvent.click(await screen.findByTestId('fold'))
    mock.addLog({ bot: 'planner', text: 'newer', from_bot: 'writer', via: 'client-local' })
    await tick()
    await screen.findByText(/^4 bot-to-bot/)
    expect(screen.getByTestId('fold').getAttribute('aria-expanded')).toBe('true')
  })

  it('loses no row when the second page of a poll fails', async () => {
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    scrollTo(300)
    for (let i = 4; i <= 1103; i++) mock.addLog({ bot: 'planner', text: `message ${i}` })
    // The second page of this poll fails, once.
    let pages = 0
    const push = mock.calls.push.bind(mock.calls)
    mock.calls.push = (...c: string[]) => {
      if (c[0].includes('after=') && ++pages === 2) mock.failLogs(500)
      return push(...c)
    }
    await tick()
    await sleep(100)
    mock.failLogs(null)
    await tick()
    await sleep(100)
    expect(screen.getByRole('button', { name: /new message/ }).textContent).toContain('1100 new')
    fireEvent.click(screen.getByRole('button', { name: /new message/ }))
    await screen.findByText('message 1103')
    expect(new Set(texts()).size).toBe(1103)
  }, 20_000)
})

describe('Bot messages only', () => {
  const rows = [
    entry(1, { text: 'from a person' }),
    entry(2, { via: 'client-local', text: 'from a program' }),
    entry(3, { from_bot: 'writer', via: 'client-local', text: 'from a bot' }),
  ]

  beforeEach(() => localStorage.setItem('zuis-logs-fold-bot-to-bot', '0'))

  it('is off at first, and on sends sender=person,bot and starts again from the newest', async () => {
    const mock = open(rows)
    await screen.findByText('from a program')
    const toggle = screen.getByRole('switch', { name: 'Bot messages only' })
    expect(toggle.getAttribute('aria-checked')).toBe('false')
    fireEvent.click(toggle)
    await waitFor(() => expect(texts()).toEqual(['from a bot', 'from a person']))
    expect(logCalls(mock).at(-1)).toBe('GET /v1/logs?before=latest&limit=50&sender=person%2Cbot'.replace('before=latest&limit=50&sender=person%2Cbot', 'sender=person%2Cbot&before=latest&limit=50'))
    expect(screen.getByTestId('where').textContent).toBe('/logs?sender=person%2Cbot')
    expect(screen.getByRole('switch', { name: 'Bot messages only' }).getAttribute('aria-checked')).toBe('true')
    fireEvent.click(screen.getByRole('switch', { name: 'Bot messages only' }))
    await screen.findByText('from a program')
    expect(screen.getByTestId('where').textContent).toBe('/logs')
  })

  it('is on from the address when the sender is exactly people and bots', async () => {
    open(rows, '/logs?sender=person,bot')
    await screen.findByText('from a bot')
    expect(screen.getByRole('switch', { name: 'Bot messages only' }).getAttribute('aria-checked')).toBe('true')
    expect(screen.queryByText('from a program')).toBeNull()
  })

  it('is off with another sender, which has a chip of its own', async () => {
    open(rows, '/logs?sender=bot')
    await screen.findByText('from a bot')
    expect(screen.getByRole('switch', { name: 'Bot messages only' }).getAttribute('aria-checked')).toBe('false')
    expect(screen.getByRole('button', { name: 'Remove filter sender: bot' })).toBeTruthy()
  })
})

describe('folding bot-to-bot', () => {
  const rows = [
    entry(1, { text: 'a person' }),
    entry(2, { from_bot: 'writer', text: 'bot one' }),
    entry(3, { from_bot: 'writer', text: 'bot two' }),
    entry(4, { from_bot: 'writer', text: 'bot failed', state: 'failed', error: 'bot_not_running' }),
    entry(5, { from_bot: 'qa', text: 'bot three' }),
  ]

  it('is on at first: a run is one row, a failed message stays, and a click opens the run', async () => {
    open(rows)
    await screen.findByText('a person')
    expect(texts()).toEqual(['bot failed', 'a person'])
    const fold = screen.getAllByRole('button', { name: /bot-to-bot message/ })
    expect(fold.map((f) => f.textContent?.replace(/^[A-Z]+/, ''))).toEqual(['1 bot-to-bot message · qa, planner', '2 bot-to-bot messages · writer, planner'])
    fireEvent.click(fold[1])
    expect(texts()).toEqual(['bot failed', 'bot two', 'bot one', 'a person'])
  })

  it('off shows every message, and the choice is kept in the browser and not in the address', async () => {
    open(rows)
    await screen.findByText('a person')
    fireEvent.click(screen.getByRole('switch', { name: 'Fold bot-to-bot' }))
    expect(texts()).toEqual(['bot three', 'bot failed', 'bot two', 'bot one', 'a person'])
    expect(screen.getByTestId('where').textContent).toBe('/logs')
    expect(localStorage.getItem('zuis-logs-fold-bot-to-bot')).toBe('0')
    cleanup()
    open(rows)
    await screen.findByText('a person')
    expect(screen.getByRole('switch', { name: 'Fold bot-to-bot' }).getAttribute('aria-checked')).toBe('false')
    expect(texts()).toHaveLength(5)
  })

  it('is not done while a filter or a search is on, and the switch is not shown', async () => {
    open(rows, '/logs?from_bot=writer')
    await screen.findByText('bot one')
    expect(texts()).toEqual(['bot failed', 'bot two', 'bot one'])
    expect(screen.queryByRole('switch', { name: 'Fold bot-to-bot' })).toBeNull()
  })

  it('goes on with Bot messages only', async () => {
    open(rows, '/logs?sender=person,bot')
    await screen.findByText('a person')
    expect(screen.getAllByRole('button', { name: /bot-to-bot message/ })).toHaveLength(2)
  })
})

describe('the rows', () => {
  it('open to the whole message, the time, the way and the buttons, and a drag over the text does not open them', async () => {
    open([entry(1, { text: 'one\ntwo\nthree', via: 'client-oidc', actor: 'nightly' })])
    const row = (await screen.findByText(/one/)).closest('[role=button]') as HTMLElement
    expect(row.getAttribute('aria-expanded')).toBe('false')
    const selection = vi.spyOn(window, 'getSelection').mockReturnValue({ toString: () => 'one' } as Selection)
    fireEvent.click(row)
    expect(row.getAttribute('aria-expanded')).toBe('false')
    selection.mockReturnValue({ toString: () => '' } as Selection)
    fireEvent.click(row)
    expect(row.getAttribute('aria-expanded')).toBe('true')
    expect(within(row).getByText('client-oidc')).toBeTruthy()
    expect(within(row).getByRole('button', { name: /Copy text/ })).toBeTruthy()
    expect(within(row).getByRole('link', { name: 'Open planner' }).getAttribute('href')).toBe('/bots/planner')
    // A button of the row is not a click on it.
    fireEvent.click(within(row).getByRole('button', { name: /Copy text/ }))
    expect(row.getAttribute('aria-expanded')).toBe('true')
    fireEvent.keyDown(row, { key: 'Enter' })
    expect(row.getAttribute('aria-expanded')).toBe('false')
    fireEvent.keyDown(row, { key: ' ' })
    expect(row.getAttribute('aria-expanded')).toBe('true')
  })

  it('open to a time of 24 hours with seconds and the zone, like the row above it', async () => {
    const at = new Date(2026, 11, 25, 2, 17, 24).toISOString()
    open([entry(1, { ts: at, text: 'timed' })])
    const row = (await screen.findByText('timed')).closest('[role=button]') as HTMLElement
    expect(row.textContent).toContain('02:17')
    fireEvent.click(row)
    const detail = within(row).getByText(/·/).textContent ?? ''
    expect(detail).toMatch(/\b02:17:24\b/)
    expect(detail).not.toMatch(/\b[AP]M\b/)
    expect(detail).toMatch(/\b(GMT|UTC|[A-Z]{2,5})\b/)
  })

  it('say who sent it: a bot by its name, a person by the name the sign-in gave, a browser as Browser', async () => {
    localStorage.setItem('zuis-logs-fold-bot-to-bot', '0')
    open([
      entry(1, { text: 'p1', via: 'web-oidc', actor: 'dana' }),
      entry(2, { text: 'p2' }),
      entry(3, { text: 'p3', via: 'client-local', actor: 'ci' }),
      entry(4, { text: 'p4', from_bot: 'writer' }),
    ])
    await screen.findByText('p4')
    const who = (text: string) => screen.getByText(text).closest('[role=button]')!.textContent
    expect(who('p1')).toContain('dana')
    expect(who('p2')).toContain('Browser')
    expect(who('p3')).toContain('ci')
    expect(who('p4')).toContain('writer')
    // A bot's text is shown as it is stored: nothing says who sent it but the name.
    expect(who('p4')).toContain('p4')
  })

  it('show failed with its code and uncertain by its word', async () => {
    open([entry(1, { state: 'failed', error: 'bot_not_running', text: 'f' }), entry(2, { state: 'uncertain', text: 'u' })])
    await screen.findByText('u')
    expect(screen.getByText('bot_not_running')).toBeTruthy()
    expect(screen.getByText('uncertain')).toBeTruthy()
  })

  it('count the failed ones that are loaded, and the link sets the state', async () => {
    const mock = open([entry(1, { state: 'failed', error: 'x', text: 'f1' }), entry(2, { state: 'failed', error: 'x', text: 'f2' }), entry(3, { text: 'ok' })])
    await screen.findByText('ok')
    fireEvent.click(screen.getByRole('button', { name: '2 failed' }))
    await waitFor(() => expect(texts()).toEqual(['f2', 'f1']))
    expect(logCalls(mock).at(-1)).toContain('state=failed')
    expect(screen.getByTestId('where').textContent).toBe('/logs?state=failed')
    expect(screen.getByRole('button', { name: 'Remove filter failed' })).toBeTruthy()
  })
})

describe('filters', () => {
  it('come from the address, are sent to the server, and a chip takes one off', async () => {
    const mock = open(ledger(3), '/logs?bot=planner&from_bot=writer&state=failed&q=deploy')
    await screen.findByText('No messages match')
    expect(logCalls(mock)[0]).toBe('GET /v1/logs?bot=planner&from_bot=writer&state=failed&q=deploy&before=latest&limit=50')
    fireEvent.click(screen.getByRole('button', { name: 'Remove filter failed' }))
    await waitFor(() => expect(screen.getByTestId('where').textContent).toBe('/logs?bot=planner&from_bot=writer&q=deploy'))
  })

  it('are set in the panel', async () => {
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    fireEvent.click(screen.getByRole('button', { name: /Filter/ }))
    const panel = screen.getByRole('dialog', { name: 'Filters' })
    fireEvent.change(within(panel).getByLabelText('State'), { target: { value: 'failed' } })
    fireEvent.click(within(panel).getByRole('button', { name: 'Programs' }))
    await waitFor(() => expect(screen.getByTestId('where').textContent).toBe('/logs?sender=person%2Cbot&state=failed'))
    expect(logCalls(mock).at(-1)).toContain('state=failed')
    // Programs was the one switched off: People and Bots are what is left.
    expect(screen.getByRole('switch', { name: 'Bot messages only' }).getAttribute('aria-checked')).toBe('true')
  })

  it('shows all three senders pressed when there is no filter, and the look follows the state', async () => {
    open(ledger(1))
    await screen.findByText('message 1')
    fireEvent.click(screen.getByRole('button', { name: /Filter/ }))
    const panel = screen.getByRole('dialog', { name: 'Filters' })
    const pill = (name: string) => within(panel).getByRole('button', { name })
    const lit = (name: string) => pill(name).className.includes('text-accent-ink')
    expect(['People', 'Programs', 'Bots'].map((n) => [pill(n).getAttribute('aria-pressed'), lit(n)])).toEqual([['true', true], ['true', true], ['true', true]])
    // A tap switches that kind off.
    fireEvent.click(pill('Programs'))
    await waitFor(() => expect(pill('Programs').getAttribute('aria-pressed')).toBe('false'))
    expect(['People', 'Programs', 'Bots'].map((n) => [pill(n).getAttribute('aria-pressed'), lit(n)])).toEqual([['true', true], ['false', false], ['true', true]])
  })

  it('search the text once the typing has stopped', async () => {
    const mock = open(ledger(3))
    await screen.findByText('message 3')
    fireEvent.change(screen.getByLabelText('Search the text of every message'), { target: { value: 'message 2' } })
    // Not at each key: the search waits for the typing to stop.
    await sleep(150)
    expect(logCalls(mock)).toHaveLength(1)
    await waitFor(() => expect(texts()).toEqual(['message 2']))
    expect(logCalls(mock).at(-1)).toBe('GET /v1/logs?q=message%202&before=latest&limit=50')
  })
})

describe('the states', () => {
  it('shows a skeleton while the first page comes', async () => {
    const mock = createMock({ delay: 0, logs: ledger(1) })
    // The log does not answer.
    const fetch = (request: Request) => (request.url.includes('/v1/logs') ? new Promise<Response>(() => {}) : mock.fetch(request))
    render(
      <ApiContext.Provider value={createApi(fetch, 'http://zuis.test', EVERYTHING)}>
        <QueryClientProvider client={createQueries()}>
          <MemoryRouter initialEntries={['/logs']}>
            <App />
          </MemoryRouter>
        </QueryClientProvider>
      </ApiContext.Provider>,
    )
    expect(await screen.findByRole('status', { name: 'Loading messages' })).toBeTruthy()
  })

  it('says No messages yet for an empty log', async () => {
    open([])
    expect(await screen.findByText('No messages yet')).toBeTruthy()
  })

  it('says No messages match, with Clear filters, for a filter that finds nothing', async () => {
    open(ledger(2), '/logs?bot=nobody')
    await screen.findByText('No messages match')
    fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }))
    await screen.findByText('message 2')
    expect(screen.getByTestId('where').textContent).toBe('/logs')
  })

  it('says it could not load, keeps the filters, and Retry reads again', async () => {
    const mock = createMock({ delay: 0, logs: ledger(2) })
    mock.failLogs(502)
    const client = createQueries()
    client.setDefaultOptions({ queries: { retry: false } })
    render(
      <ApiContext.Provider value={createApi(mock.fetch, 'http://zuis.test', EVERYTHING)}>
        <QueryClientProvider client={client}>
          <MemoryRouter initialEntries={['/logs?bot=planner']}>
            <App />
            <Where />
          </MemoryRouter>
        </QueryClientProvider>
      </ApiContext.Provider>,
    )
    await screen.findByText('Could not load messages')
    expect(screen.getByTestId('where').textContent).toBe('/logs?bot=planner')
    mock.failLogs(null)
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await screen.findByText('message 2')
  })

  it('shows the logo with / Logs and the title of the page', async () => {
    open(ledger(1))
    await screen.findByText('message 1')
    expect(screen.getByText('/ Logs')).toBeTruthy()
    expect(document.title).toBe('Logs · zuis')
  })
})

describe('from a bot', () => {
  it('has a Logs button on the header that opens the logs of that bot only', async () => {
    open(ledger(1), '/bots/docs-bot')
    const link = await screen.findByRole('link', { name: 'Logs of docs-bot' })
    expect(link.getAttribute('href')).toBe('/logs?bot=docs-bot')
    fireEvent.click(link)
    await screen.findByText('/ Logs')
    expect(screen.getByRole('button', { name: 'Remove filter to docs-bot' })).toBeTruthy()
  })
})
