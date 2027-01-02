// The queue and what a bot waits for, on its page and in the list, by what zuisd
// answers (@ref CORE-14, @ref CORE-15).
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, configure, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import { fullWidth } from '@/lib/composerPrefs'
import { makeBot } from '@/mock/fixtures'
import { createMock } from '@/mock/server'
import { App } from './App'

// The whole app is rendered for each test, which on a busy machine takes more
// than the second that is waited by default.
configure({ asyncUtilTimeout: 5000 })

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

function open(status: 'working' | 'blocked' | 'idle' = 'working', extra: { waiting_for?: string; kind?: string; while_working?: string; can_steer?: boolean | null } = {}, events = false) {
  const reason = status === 'idle' ? 'ready' : status
  const bot = makeBot('helper', status, reason, extra)
  const mock = createMock({ delay: 60_000, bots: [bot] })
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  /** The bodies of the sends, which `mock.calls` does not keep. */
  const sent: unknown[] = []
  const fetch = async (request: Request) => {
    if (request.method === 'POST' && request.url.endsWith('/messages')) sent.push(await request.clone().json())
    return mock.fetch(request)
  }
  const start = () =>
    render(
      <ApiContext.Provider value={createApi(fetch, 'http://zuis.test', { ...EVERYTHING, events })}>
        <QueryClientProvider client={client}>
          <MemoryRouter initialEntries={['/bots/helper']}>
            <App />
          </MemoryRouter>
        </QueryClientProvider>
      </ApiContext.Provider>,
    )
  return { mock, start, bot, client, sent }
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

const write = (text: string) => fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: text } })
const button = (name: string) => screen.queryByRole('button', { name })

describe('sending to a bot that is not ready', () => {
  it('queues, and the message is listed at once', async () => {
    for (const status of ['working', 'blocked'] as const) {
      const s = open(status)
      s.start()
      await screen.findByRole('textbox', { name: 'Message' })
      write('and then the docs')
      fireEvent.click(await screen.findByRole('button', { name: 'Send: Queue' }))
      await waitFor(() => expect(texts()).toEqual(['and then the docs']))
      expect(posted(s.mock)).toEqual(['POST /v1/bots/helper/messages'])
      expect(screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Message' }).value).toBe('')
      cleanup()
    }
  })

  it('offers the stop of the turn only while it works', async () => {
    const s = open()
    s.start()
    await screen.findByRole('button', { name: 'Stop this turn' })
    cleanup()
    open('blocked').start()
    await screen.findByRole('textbox', { name: 'Message' })
    expect(button('Stop this turn')).toBeNull()
  })

  it('says a refused stop of the turn', async () => {
    vi.stubGlobal('WebSocket', FakeSocket)
    const s = open('working', {}, true)
    s.start()
    await screen.findByRole('button', { name: 'Stop this turn' })
    // Blocked since the page last heard of it.
    Object.assign(s.bot, { status: 'blocked', reason: 'blocked' })
    fireEvent.click(button('Stop this turn')!)
    // zuisd's words, not ours for the code.
    expect(await screen.findByText('helper: no key was pressed, the bot is at a question')).toBeTruthy()
  })

  it('says after a stop what follows, only when something waits', async () => {
    await waiting(['one'])
    await waitFor(() => expect(button('Stop this turn')!.title).toBe('Stops this turn. The next waiting message is sent after it.'))
    cleanup()
    open().start()
    expect((await screen.findByRole('button', { name: 'Stop this turn' })).title).toBe('Stop this turn')
  })

  it('asks before Stop bot with the number that waits, and stops', async () => {
    const { mock } = await waiting(['one', 'two'])
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Bot menu' }), { button: 0, ctrlKey: false, pointerType: 'mouse' })
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Stop bot' }))
    const asked = screen.getByRole('alertdialog')
    expect(asked.textContent).toContain('2 waiting messages are cancelled. Their text stays in Logs.')
    fireEvent.click(within(asked).getByRole('button', { name: 'Stop bot' }))
    await waitFor(() => expect(queue()).toBeNull())
    expect(posted(mock)).toEqual(['POST /v1/bots/helper/stop'])
  })

  it('says the number before a switch of session too', async () => {
    const { mock } = await waiting(['one'])
    fireEvent.click(screen.getByRole('button', { name: 'Sessions' }))
    fireEvent.click(await screen.findByText('Check the sample module'))
    const asked = screen.getByRole('alertdialog')
    expect(asked.textContent).toContain('1 waiting message is cancelled. Its text stays in Logs.')
    fireEvent.click(within(asked).getByRole('button', { name: 'Switch' }))
    await waitFor(() => expect(posted(mock)).toEqual(['POST /v1/bots/helper/stop', 'POST /v1/bots/helper/start']))
  })
})

/** Opens the menu beside Send, with something to send. */
async function otherWays() {
  await screen.findByRole('textbox', { name: 'Message' })
  write('and then the docs')
  fireEvent.pointerDown(await screen.findByRole('button', { name: 'Other ways to send' }), { button: 0, ctrlKey: false, pointerType: 'mouse' })
  await screen.findByRole('menu')
}
const way = (name: 'Queue' | 'Steer' | 'Send now') => screen.getByRole('menuitem', { name: new RegExp(`^${name}(?! now)`) })
const off = (el: HTMLElement) => el.getAttribute('aria-disabled') === 'true'

describe('the ways to send', () => {
  it('are a plain Send for a ready bot with nothing waiting', async () => {
    const s = open('idle')
    s.start()
    await screen.findByRole('textbox', { name: 'Message' })
    expect(button('Send')).toBeTruthy()
    expect(button('Other ways to send')).toBeNull()
  })

  it('name the default of the bot on the button, which sends without a mode', async () => {
    for (const [def, word] of [
      ['queue', 'Queue'],
      ['steer', 'Steer'],
    ]) {
      const s = open('working', { while_working: def })
      s.start()
      await screen.findByRole('textbox', { name: 'Message' })
      write('and then the docs')
      fireEvent.click(await screen.findByRole('button', { name: `Send: ${word}` }))
      await waitFor(() => expect(s.sent).toEqual([{ text: 'and then the docs' }]))
      cleanup()
    }
  })

  it('send the way picked once, and the button is the default again', async () => {
    for (const [name, mode] of [
      ['Queue', 'queue'],
      ['Steer', 'steer'],
      ['Send now', 'now'],
    ] as const) {
      const s = open('working')
      s.start()
      await otherWays()
      fireEvent.click(way(name))
      await waitFor(() => expect(s.sent).toEqual([{ text: 'and then the docs', mode }]))
      expect(await screen.findByRole('button', { name: 'Send: Queue' })).toBeTruthy()
      cleanup()
    }
  })

  it('have Steer off with its reason where Grok cannot be steered, and say the button uses Queue', async () => {
    const s = open('working', { kind: 'grok', while_working: 'steer', can_steer: false })
    s.start()
    await otherWays()
    expect(off(way('Steer'))).toBe(true)
    expect(way('Steer').textContent).toContain('Grok would hold the text until the turn ends')
    expect(way('Steer').textContent).toContain('Profile default')
    expect(way('Queue').textContent).toContain('Used on this bot')
    expect(screen.getByTestId('send').textContent?.trim()).toBe('Queue')
  })

  it('offer Steer without a reason while it is not known', async () => {
    open('working', { kind: 'grok', can_steer: null }).start()
    await otherWays()
    expect(off(way('Steer'))).toBe(false)
    expect(way('Steer').textContent).toContain('Typed in now, while it works.')
  })

  it('say at a question that nothing is typed into it and nothing is stopped', async () => {
    open('blocked', { waiting_for: 'permission', while_working: 'steer' }).start()
    await otherWays()
    expect(off(way('Steer'))).toBe(true)
    expect(way('Steer').textContent).toContain('Not now: text is never typed into a question.')
    expect(way('Send now').textContent).toContain('Waits first in line until the question is answered. Nothing is stopped')
    expect(screen.getByTestId('send').textContent?.trim()).toBe('Queue')
  })

  it('speak of no question where the bot waits for something else', async () => {
    open('blocked', { waiting_for: 'draft' }).start()
    await otherWays()
    expect(off(way('Steer'))).toBe(true)
    expect(way('Steer').textContent).toContain('Not now: the bot is not in a turn.')
    expect(way('Steer').textContent).not.toContain('question')
    expect(way('Send now').textContent).toContain('Waits first in line. Nothing is stopped.')
  })

  it('speak of no turn for a ready bot with messages waiting', async () => {
    const s = open('idle')
    s.mock.addQueued('helper', { text: 'one' })
    s.start()
    await screen.findByRole('region', { name: 'Queue' })
    await otherWays()
    expect(off(way('Steer'))).toBe(true)
    expect(way('Steer').textContent).toContain('Not now: the bot is not in a turn.')
    expect(way('Send now').textContent).toContain('Sends this ahead of the queue.')
    expect(way('Send now').textContent).not.toContain('turn')
  })

  it('show a steer that had to wait in the queue', async () => {
    // Blocked since the page last heard of it.
    vi.stubGlobal('WebSocket', FakeSocket)
    const s = open('working', {}, true)
    s.start()
    await act(async () => FakeSocket.all.at(-1)?.onopen?.())
    await otherWays()
    Object.assign(s.bot, { status: 'blocked', reason: 'blocked', waiting_for: 'permission' })
    fireEvent.click(way('Steer'))
    await waitFor(() => expect(texts()).toEqual(['and then the docs']))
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
