import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createMock } from '@/mock/server'
import { written } from '@/test/setup'
import { App } from './App'

class FakeSocket {
  static all: FakeSocket[] = []
  onopen: (() => void) | null = null
  onmessage: ((e: { data: string }) => void) | null = null
  onclose: (() => void) | null = null
  closed = false
  readonly url: string
  constructor(url: string) {
    this.url = url
    FakeSocket.all.push(this)
  }
  close() {
    this.closed = true
  }
}

let wide = true
const widthChanged = new Set<() => void>()
const resize = (to: boolean) =>
  act(async () => {
    wide = to
    widthChanged.forEach((changed) => changed())
  })

const socket = () => FakeSocket.all.at(-1)!
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms))

beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('WebSocket', FakeSocket)
  FakeSocket.all = []
  written.length = 0
  wide = true
  window.matchMedia = (query: string) =>
    ({
      get matches() {
        return wide && query.includes('768')
      },
      media: query,
      addEventListener: (_: string, changed: () => void) => widthChanged.add(changed),
      removeEventListener: (_: string, changed: () => void) => widthChanged.delete(changed),
    }) as unknown as MediaQueryList
  localStorage.setItem('zuis-bot-view:docs-bot', 'terminal')
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

/** A bot on its Terminal, on a mock whose screen reads can be counted, changed and held. */
async function terminal() {
  const mock = createMock({ delay: 0 })
  const reads: string[] = []
  const pane = { text: 'one\r\ntwo\r\n', hold: null as Promise<void> | null }
  const fetch = async (request: Request) => {
    const url = new URL(request.url)
    if (!url.pathname.endsWith('/screen')) return mock.fetch(request)
    reads.push(url.search)
    const text = pane.text
    await pane.hold
    const body = { bot: 'docs-bot', epoch: 1, at: new Date().toISOString(), text, cols: 120, rows: 40 }
    return new Response(JSON.stringify(body), { headers: { 'Content-Type': 'application/json' } })
  }
  render(
    <ApiContext.Provider value={createApi(fetch, 'http://zuis.test', { ...EVERYTHING, events: true })}>
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter initialEntries={['/bots/docs-bot']}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  await pass(50)
  return { reads, pane, calls: mock.calls, shown: () => screen.getByTestId('terminal').textContent }
}

const notice = () => act(async () => socket().onmessage?.({ data: '{"channel":"terminal"}' }))

describe('a live Terminal', () => {
  it('listens to its bot and reads only when told, while the socket is open', async () => {
    const t = await terminal()
    expect(socket().url).toMatch(/^ws:\/\/[^/]+\/v1\/bots\/docs-bot\/events$/)
    await act(async () => socket().onopen?.())
    await pass(50)
    const before = t.reads.length
    await pass(10_000)
    expect(t.reads.length).toBe(before)

    t.pane.text = 'changed'
    await notice()
    await pass(50)
    expect(t.reads.length).toBe(before + 1)
    expect(t.shown()).toContain('changed')
  })

  it('polls every 2 s while the socket is down, and connects again', async () => {
    const t = await terminal()
    await act(async () => socket().onopen?.())
    await pass(50)
    const before = t.reads.length
    await act(async () => socket().onclose?.())
    await pass(4_100)
    expect(t.reads.length).toBeGreaterThanOrEqual(before + 2)
    expect(FakeSocket.all.length).toBeGreaterThan(1)
  })

  it('does not lose a notice that comes during a read', async () => {
    const t = await terminal()
    await act(async () => socket().onopen?.())
    await pass(50)
    let answer = () => {}
    t.pane.hold = new Promise((ok) => (answer = ok))
    await notice()
    await pass(10)
    t.pane.text = 'last words'
    await notice()
    t.pane.hold = null
    answer()
    await pass(50)
    expect(t.shown()).toContain('last words')
  })

  it('draws what is visible with its colours, in one write that starts with a reset', async () => {
    const t = await terminal()
    expect(t.reads.at(-1)).toBe('?format=ansi&source=visible')
    expect(written.at(-1)).toBe('\x1b[?25l\x1bcone\r\ntwo')
  })

  it('opens the history above, deeper at each reach of the top, and returns to live', async () => {
    const t = await terminal()
    fireEvent.wheel(screen.getByTestId('terminal').querySelector('.overflow-auto')!, { deltaY: -40 })
    await pass(50)
    expect(t.reads.at(-1)).toBe('?format=ansi&source=recent&lines=200')
    const held = screen.getByTestId('history')
    Object.defineProperties(held, { scrollHeight: { value: 900, configurable: true }, clientHeight: { value: 300 } })
    held.scrollTop = 0
    fireEvent.scroll(held)
    await pass(50)
    expect(t.reads.at(-1)).toBe('?format=ansi&source=recent&lines=400')
    fireEvent.click(screen.getByRole('button', { name: 'Back to live' }))
    expect(screen.queryByTestId('history')).toBeNull()
  })

  it('opens the history by a wheel over the text, which xterm never gets', async () => {
    await terminal()
    const screenEl = screen.getByTestId('terminal').querySelector('.xterm-screen')!
    // xterm takes what reaches it, so that nothing around it scrolls.
    let taken = 0
    screenEl.addEventListener('wheel', (e) => {
      taken++
      e.stopPropagation()
    })
    fireEvent.wheel(screenEl, { deltaY: -40 })
    await pass(50)
    expect(screen.queryByTestId('history')).toBeTruthy()
    expect(taken).toBe(0)
  })

  it('keeps the history open across the width of a phone, and beside the sessions', async () => {
    await terminal()
    fireEvent.click(screen.getByRole('button', { name: 'Earlier output' }))
    await pass(50)
    const history = screen.getByTestId('history')
    await resize(false)
    await resize(true)
    fireEvent.click(screen.getByRole('button', { name: 'Sessions' }))
    await pass(50)
    expect(screen.getByTestId('history')).toBe(history)
  })

  it('reads an open list of sessions again when the transcript changes', async () => {
    const t = await terminal()
    await act(async () => socket().onopen?.())
    fireEvent.click(screen.getByRole('button', { name: 'Sessions' }))
    await pass(50)
    const listed = () => t.calls.filter((c) => c.endsWith('/sessions')).length
    const before = listed()
    await act(async () => socket().onmessage?.({ data: '{"channel":"transcript"}' }))
    await pass(50)
    expect(listed()).toBe(before + 1)
  })
})
