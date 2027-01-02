// The Logs page with what waits, what was cancelled and how a message was sent
// (@ref SERVER-11, @ref CORE-14).
import { QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, configure, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApi, EVERYTHING, type Fetch } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createQueries } from '@/api/session'
import { LOGS_POLL_MS } from '@/api/useLogs'
import { howSent, stillWaiting, waitsWords, type LogEntry, type QueuedEntry } from '@/lib/logs'
import { makeBot } from '@/mock/fixtures'
import { createMock } from '@/mock/server'
import { App } from './App'

// The whole app is rendered for each test, which on a busy machine takes more
// than the second that is waited by default.
configure({ asyncUtilTimeout: 5000 })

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
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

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

/** `wait` are sent to a working bot, so they wait; `tap` may change a request or its answer. */
function open({ rows = [entry(1)], wait = [] as string[], path = '/logs', tap }: { rows?: LogEntry[]; wait?: string[]; path?: string; tap?: (real: Fetch) => Fetch } = {}) {
  const bot = makeBot('planner', 'working', 'working')
  const mock = createMock({ delay: 60_000, logs: rows, bots: [bot, makeBot('writer', 'blocked', 'blocked', { waiting_for: 'trust' })] })
  const ids = wait.map((text) => mock.addQueued('planner', { text }))
  const client = createQueries()
  client.setDefaultOptions({ queries: { retry: false } })
  render(
    <ApiContext.Provider value={createApi(tap ? tap(mock.fetch) : mock.fetch, 'http://zuis.test', EVERYTHING)}>
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[path]}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  return { mock, bot, ids }
}

const block = () => screen.queryByRole('group', { name: 'Waiting now' })
const waiting = () => (block() ? within(block()!).queryAllByTestId('log-text').map((e) => e.textContent) : [])
const head = () => block()!.firstElementChild!.textContent
const list = () => screen.getByTestId('log-list')
const row = (text: string) => screen.getByText(text).closest('[role=button]') as HTMLElement
const poll = () => act(async () => void vi.advanceTimersByTime(LOGS_POLL_MS))
const remove = (mock: ReturnType<typeof createMock>, id: number) =>
  mock.fetch(new Request(`http://zuis.test/v1/bots/planner/queue/${id}`, { method: 'DELETE' }))

describe('what waits, in Logs', () => {
  it('is above the newest row, the oldest first, with what it waits for', async () => {
    const s = open({ wait: ['one', 'two'] })
    await screen.findByText('message 1')
    expect(waiting()).toEqual(['one', 'two'])
    expect(head()).toBe('Waiting now · 2')
    expect(list().firstElementChild).toBe(block())
    expect(row('one').textContent).toContain('queued · waits for the turn to end')
    expect(s.ids.length).toBe(2)
  })

  it('is replaced whole at a poll, and a cancelled one gets its row', async () => {
    const { mock, ids } = open({ wait: ['one', 'two'] })
    await screen.findByText('message 1')
    await remove(mock, ids[0])
    await poll()
    await waitFor(() => expect(waiting()).toEqual(['two']))
    // Once: as its row now, not as one that waits too.
    expect(screen.getAllByText('one')).toHaveLength(1)
    expect(row('one').textContent).toContain('cancelled')
    fireEvent.click(row('one'))
    expect(row('one').textContent).toContain('Deleted from the queue. The bot did not get it.')
  })

  it('stays as it was when a poll fails', async () => {
    const { mock } = open({ wait: ['one'] })
    await screen.findByText('message 1')
    mock.failLogs(503)
    await poll()
    expect(await screen.findByText(/Can't reach zuisd/)).toBeTruthy()
    expect(waiting()).toEqual(['one'])
  })

  it('is not taken from a read of older rows', async () => {
    const rows = Array.from({ length: 60 }, (_, i) => entry(i + 1))
    const { mock } = open({ rows, wait: ['one'] })
    await screen.findByText('message 60')
    mock.addQueued('planner', { text: 'two' })
    fireEvent.click(screen.getByRole('button', { name: 'Load older' }))
    await screen.findByText('message 1')
    expect(waiting()).toEqual(['one'])
  })

  it('counts with a + at the limit of the request, 30 on a phone', async () => {
    for (const [isDesktop, limit] of [
      [true, 50],
      [false, 30],
    ] as const) {
      desktop = isDesktop
      open({ wait: Array.from({ length: limit + 5 }, (_, i) => `w${i}`) })
      await screen.findByText('w0')
      expect(head()).toBe(`Waiting now · ${limit}+`)
      cleanup()
    }
  })

  it('follows the filters as zuisd answers them', async () => {
    // zuisd's answer has a waiting message that this page would not have matched.
    open({
      wait: ['one'],
      path: '/logs?q=nothing-has-this',
      tap: (real) => async (request) => {
        const url = new URL(request.url)
        url.searchParams.delete('q')
        return real(url.pathname === '/v1/logs' ? new Request(url, request) : request)
      },
    })
    await screen.findByText('message 1')
    expect(waiting()).toEqual(['one'])
  })

  it('is all there is under Queued, with no count of rows and no empty state', async () => {
    open({ wait: ['one'], path: '/logs?state=queued' })
    await screen.findByText('one')
    expect(screen.queryByText(/start of the log/)).toBeNull()
    expect(screen.queryByText('No messages match')).toBeNull()
    cleanup()
    open({ path: '/logs?state=queued' })
    expect(await screen.findByText('No messages match')).toBeTruthy()
  })

  /**
   * A layout of the rows, which the page has none of here: each is 50 px high,
   * 150 when open, the next under it, from 100 px down, all moved up by what is
   * scrolled.
   */
  const layout = () => {
    const high = (r: Element) => (r.getAttribute('aria-expanded') === 'true' ? 150 : 50)
    vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(function (this: HTMLElement) {
      return [...this.querySelectorAll('[data-id]')].reduce((sum, r) => sum + high(r), 0)
    })
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      const rows = [...document.querySelectorAll('[data-testid=log-list] [data-id]')]
      const index = rows.indexOf(this)
      if (index < 0) return new DOMRect(0, 0, 0, 500)
      const scrolled = screen.getByTestId('log-scroll').scrollTop
      return new DOMRect(0, 100 + rows.slice(0, index).reduce((sum, r) => sum + high(r), 0) - scrolled, 0, high(this))
    })
  }
  const scrollTo = (px: number) => {
    const scroller = screen.getByTestId('log-scroll')
    scroller.scrollTop = px
    fireEvent.scroll(scroller)
    return scroller
  }

  it('does not move what a reader further down has before them', async () => {
    layout()
    const { mock } = open({ rows: [entry(1), entry(2), entry(3)], wait: ['one'] })
    await screen.findByText('message 1')
    // Past the waiting one: the newest row is at the top of the view. The second
    // scroll renders nothing, and is the one that counts.
    scrollTo(60)
    const scroller = scrollTo(160)
    mock.addQueued('planner', { text: 'two' })
    await poll()
    await waitFor(() => expect(waiting()).toEqual(['one', 'two']))
    expect(scroller.scrollTop).toBe(210)
  })

  it('holds the next row when the one at the top of the view is gone', async () => {
    layout()
    const { mock, ids } = open({ wait: ['one', 'two', 'three'] })
    await screen.findByText('message 1')
    const scroller = scrollTo(120)
    await remove(mock, ids[0])
    await poll()
    await waitFor(() => expect(waiting()).toEqual(['two', 'three']))
    // 'two' was 30 px down, and stays there: 'one' above it is gone.
    expect(scroller.scrollTop).toBe(70)
  })

  it('scrolls nothing at a click, with the page scrolled', async () => {
    layout()
    open({ wait: ['one', 'two'] })
    await screen.findByText('message 1')
    const scroller = scrollTo(120)
    fireEvent.click(row('two'))
    expect(row('two').getAttribute('aria-expanded')).toBe('true')
    expect(scroller.scrollTop).toBe(120)
    fireEvent.click(row('two'))
    expect(scroller.scrollTop).toBe(120)
    // Nor at the next read, which finds it as it is.
    await poll()
    expect(scroller.scrollTop).toBe(120)
  })

  it('does not move a reader inside the block when one joins its end', async () => {
    layout()
    const { mock } = open({ wait: ['one', 'two'] })
    await screen.findByText('message 1')
    const scroller = scrollTo(120)
    mock.addQueued('planner', { text: 'three' })
    await poll()
    await waitFor(() => expect(waiting()).toEqual(['one', 'two', 'three']))
    expect(scroller.scrollTop).toBe(120)
  })

  it('leaves a reader at the top where they are', async () => {
    layout()
    const { mock, ids } = open({ wait: ['one', 'two'] })
    await screen.findByText('message 1')
    await remove(mock, ids[0])
    await poll()
    await waitFor(() => expect(waiting()).toEqual(['two']))
    expect(screen.getByTestId('log-scroll').scrollTop).toBe(0)
  })
})

describe('rows of the send log with the queue', () => {
  it('say how they were sent and how long they waited, where they were typed', async () => {
    const at = (state: string, extra: Partial<LogEntry>) => howSent(entry(1, { state, ts: stamp(0), ...extra }))
    expect(at('delivered', { mode: 'queue', queued_at: stamp(4) })).toEqual(['waited 4 min'])
    expect(at('delivered', { mode: 'now', queued_at: stamp(130) })).toEqual(['now', 'waited 2 h'])
    expect(at('delivered', { mode: 'steer' })).toEqual(['steer'])
    expect(at('uncertain', { mode: 'queue', queued_at: stamp(1) })).toEqual(['waited 1 min'])
    expect(at('delivered', { mode: 'queue', queued_at: stamp(0.9) })).toEqual([])
    expect(at('cancelled', { mode: 'queue', queued_at: stamp(9) })).toEqual([])
    expect(at('failed', { mode: 'now', queued_at: stamp(9) })).toEqual(['now'])
    open({ rows: [entry(1, { mode: 'steer' })] })
    await screen.findByText('message 1')
    expect(row('message 1').textContent).toContain('steer')
  })

  it('say why a cancelled one was never typed', async () => {
    open({
      rows: [
        entry(1, { state: 'cancelled', error: 'bot_stopped' }),
        entry(2, { state: 'cancelled', error: 'bot_removed', bot: 'old-helper' }),
        entry(3, { state: 'uncertain' }),
      ],
    })
    await screen.findByText('message 1')
    for (const text of ['message 1', 'message 2', 'message 3']) fireEvent.click(row(text))
    expect(row('message 1').textContent).toContain('The bot stopped before this was sent.')
    expect(within(row('message 1')).getByRole('link', { name: 'Open planner' })).toBeTruthy()
    expect(row('message 2').textContent).toContain('cancelled · the bot was removed')
    expect(within(row('message 2')).queryByRole('link')).toBeNull()
    expect(row('message 3').textContent).toContain('zuis could not confirm that the bot got this. It may have it, so it is not sent again. Look in the chat first.')
  })

  it('word what is waited for, by the reason where nothing else is named', () => {
    const words = (reason: string | null, waiting_for: string | null) => waitsWords({ reason, waiting_for } as QueuedEntry)
    expect(words('blocked', 'permission')).toBe('waits for your permission')
    expect(words('blocked', 'trust')).toBe('waits for trust')
    expect(words('blocked', 'sign_in')).toBe('waits for sign-in')
    expect(words('blocked', 'picker')).toBe('waits for a menu to close')
    expect(words('blocked', 'draft')).toBe('waits for an empty input box')
    expect(words('working', null)).toBe('waits for the turn to end')
    expect(words('blocked', 'other')).toBe('waits until the bot is ready')
    expect(words(null, null)).toBe('waits until the bot is ready')
    expect(words('unknown', 'something new')).toBe('waits until the bot is ready')
  })

  it('leaves out of the block what has its row among those held', () => {
    const queued = [{ queue_id: 1 }, { queue_id: 2 }] as QueuedEntry[]
    expect(stillWaiting(queued, [entry(9, { queue_id: 1 })]).map((q) => q.queue_id)).toEqual([2])
  })

  it('shows once a message that a late answer still has as waiting', async () => {
    // Both in one answer, as when two of them cross.
    open({
      rows: [entry(1, { text: 'one', queue_id: 7 })],
      tap: (real) => async (request) => {
        const answer = await real(request)
        if (!new URL(request.url).pathname.endsWith('/v1/logs')) return answer
        const page = (await answer.json()) as object
        const late: QueuedEntry = { queue_id: 7, bot: 'planner', via: 'web-password', text: 'one', mode: 'queue', queued_at: stamp(1) }
        return new Response(JSON.stringify({ ...page, queued: [late] }), { headers: { 'Content-Type': 'application/json' } })
      },
    })
    await screen.findByText('one')
    expect(block()).toBeNull()
    expect(screen.getAllByText('one')).toHaveLength(1)
  })
})
