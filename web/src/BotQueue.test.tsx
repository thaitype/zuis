// The queue and what a bot waits for, on its page and in the list, by what zuisd
// answers (@ref CORE-14, @ref CORE-15).
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import { fullWidth } from '@/lib/composerPrefs'
import { makeBot } from '@/mock/fixtures'
import { createMock } from '@/mock/server'
import { App } from './App'

class FakeSocket {
  static all: FakeSocket[] = []
  onopen: (() => void) | null = null
  onmessage: ((e: { data: string }) => void) | null = null
  onclose: (() => void) | null = null
  constructor() {
    FakeSocket.all.push(this)
  }
  close() {}
}

beforeEach(() => {
  window.matchMedia = (query: string) =>
    ({ matches: query.includes('768'), media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  FakeSocket.all = []
})

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  localStorage.clear()
})

function open(status: 'working' | 'blocked' | 'idle' = 'working', extra: { waiting_for?: string; kind?: string } = {}, events = false) {
  const reason = status === 'idle' ? 'ready' : status
  const bot = makeBot('helper', status, reason, extra)
  const mock = createMock({ delay: 60_000, bots: [bot] })
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const start = () =>
    render(
      <ApiContext.Provider value={createApi(mock.fetch, 'http://zuis.test', { ...EVERYTHING, events })}>
        <QueryClientProvider client={client}>
          <MemoryRouter initialEntries={['/bots/helper']}>
            <App />
          </MemoryRouter>
        </QueryClientProvider>
      </ApiContext.Provider>,
    )
  return { mock, start, bot, client }
}

/** A working bot with these messages waiting, on its page. */
async function waiting(texts = ['one', 'two', 'three'], events = false) {
  const s = open('working', {}, events)
  const ids = texts.map((text) => s.mock.addQueued('helper', { text }))
  s.start()
  await screen.findByRole('region', { name: 'Queue' })
  return { ...s, ids }
}

const queue = () => screen.queryByRole('region', { name: 'Queue' })
const rows = () => within(queue()!).queryAllByRole('listitem')
const texts = () => rows().map((r) => r.querySelector('[title]:not(button):not([title^="person"])')?.textContent)
const press = (row: number, name: string) => fireEvent.click(within(rows()[row]).getByRole('button', { name }))
const posted = (mock: ReturnType<typeof createMock>) => mock.calls.filter((c) => !c.startsWith('GET'))

describe('the queue on a bot’s page', () => {
  it('lists what waits, and what it waits for', async () => {
    await waiting()
    expect(texts()).toEqual(['one', 'two', 'three'])
    expect(queue()!.textContent).toContain('3 waiting· sends the first when this turn ends')
  })

  it('deletes a message in zuisd', async () => {
    const { mock, ids } = await waiting()
    press(1, 'Delete')
    await waitFor(() => expect(texts()).toEqual(['one', 'three']))
    expect(posted(mock)).toEqual([`DELETE /v1/bots/helper/queue/${ids[1]}`])
  })

  it('moves a message, and shows the order zuisd has then', async () => {
    const { mock, ids } = await waiting()
    press(2, 'Move up')
    await waitFor(() => expect(texts()).toEqual(['one', 'three', 'two']))
    expect(posted(mock)).toEqual([`POST /v1/bots/helper/queue/${ids[2]}/move`])
  })

  it('deletes all after the question', async () => {
    const { mock } = await waiting()
    fireEvent.click(screen.getByRole('button', { name: 'Delete all…' }))
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Delete all' }))
    await waitFor(() => expect(queue()).toBeNull())
    expect(posted(mock)).toEqual(['DELETE /v1/bots/helper/queue'])
  })

  it('says a refusal and shows the queue as zuisd has it', async () => {
    const { mock, ids } = await waiting()
    // Gone before the click, as when it was typed meanwhile.
    await mock.fetch(new Request(`http://zuis.test/v1/bots/helper/queue/${ids[0]}`, { method: 'DELETE' }))
    press(0, 'Delete')
    expect(await screen.findByText('That message is being typed, or has left the queue.')).toBeTruthy()
    await waitFor(() => expect(texts()).toEqual(['two', 'three']))
  })

  it('is read again when zuisd says the queue changed, and so is the list', async () => {
    vi.stubGlobal('WebSocket', FakeSocket)
    const { mock } = await waiting(['one'], true)
    const socket = () => FakeSocket.all.at(-1)!
    await act(async () => socket().onopen?.())
    mock.addQueued('helper', { text: 'from another page' })
    const before = mock.calls.length
    await act(async () => socket().onmessage?.({ data: '{"channel":"queue"}' }))
    await waitFor(() => expect(texts()).toEqual(['one', 'from another page']))
    expect(mock.calls.slice(before)).toContain('GET /v1/bots')
  })

  it('says what the first waits for', async () => {
    for (const [waitingFor, words] of [
      ['permission', 'goes when the question is answered'],
      ['trust', 'goes when the folder is trusted'],
      ['sign_in', 'goes after the sign-in'],
      ['picker', 'goes when the menu is closed'],
      ['draft', 'goes when the box is empty'],
      ['other', 'sends the first when the bot is ready'],
    ]) {
      const s = open('blocked', { waiting_for: waitingFor })
      s.mock.addQueued('helper', { text: 'one' })
      s.start()
      await waitFor(() => expect(queue()?.textContent).toContain(words))
      cleanup()
    }
    const s = open()
    s.mock.addQueued('helper', { text: 'one', state: 'sending' })
    s.start()
    await waitFor(() => expect(queue()?.textContent).toContain('sending the first one'))
  })
})

describe('what a bot waits for, on its page', () => {
  it('is the same in the banner and the queue, also with no news of the queue', async () => {
    vi.stubGlobal('WebSocket', FakeSocket)
    const { mock, bot, client } = await waiting(['one'], true)
    // With the socket open the queue is not asked for on a timer.
    await act(async () => FakeSocket.all.at(-1)!.onopen?.())
    expect(queue()!.textContent).toContain('sends the first when this turn ends')
    const before = mock.calls.length
    Object.assign(bot, { status: 'blocked', reason: 'blocked', waiting_for: 'permission' })
    await act(() => client.invalidateQueries({ queryKey: ['bots'] }))
    expect(await screen.findByText('Waits for your permission')).toBeTruthy()
    await waitFor(() => expect(queue()!.textContent).toContain('goes when the question is answered'))
    expect(mock.calls.slice(before)).not.toContain('GET /v1/bots/helper/queue')
  })

  it('is as wide as the composer, by the same setting', async () => {
    for (const wide of [false, true]) {
      fullWidth.set(wide)
      const s = open('blocked', { waiting_for: 'permission' })
      s.mock.addQueued('helper', { text: 'one' })
      s.start()
      await screen.findByRole('region', { name: 'Queue' })
      const box = (el: Element) => el.closest('[class*="max-w-[820px]"]') !== null
      expect(box(screen.getByRole('textbox', { name: 'Message' }))).toBe(!wide)
      expect(box(queue()!)).toBe(!wide)
      expect(box(screen.getByText('Waits for your permission'))).toBe(!wide)
      cleanup()
    }
    fullWidth.set(false)
  })

  it('is said, and Open terminal shows the terminal and presses no key', async () => {
    const s = open('blocked', { waiting_for: 'trust' })
    s.start()
    // A blocked bot is shown on its terminal.
    await screen.findByText('Waits for trust in its folder')
    expect(screen.queryByRole('button', { name: 'Open terminal' })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'transcript' }))
    fireEvent.click(screen.getByRole('button', { name: 'Open terminal' }))
    expect(screen.getByRole('button', { name: 'terminal' }).getAttribute('aria-pressed')).toBe('true')
    expect(screen.queryByRole('button', { name: 'Stop this turn' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Interrupt' })).toBeNull()
    expect(posted(s.mock)).toEqual([])
  })

  it('is not said for a bot that waits for nothing', async () => {
    const s = open('idle')
    s.start()
    await screen.findByRole('textbox', { name: 'Message' })
    // No title of any banner, the one for an unnamed reason included.
    expect(screen.queryByText(/^(Waits for|Not signed in|A menu is open|There is text|Not ready for)/)).toBeNull()
    expect(queue()).toBeNull()
  })

  it('is in the list, with the number that waits', async () => {
    const s = open('blocked', { waiting_for: 'sign_in' })
    s.mock.addQueued('helper', { text: 'one' })
    s.mock.addQueued('helper', { text: 'two' })
    s.start()
    const row = await screen.findByTestId('bot-row')
    expect(row.querySelector('.status-tag')?.textContent).toBe('sign in')
    expect(within(row).getByTitle('2 messages wait').textContent).toContain('2')
  })
})
