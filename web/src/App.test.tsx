import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import { createApi, EVERYTHING, ZUISD } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createMock } from '@/mock/server'
import { makeBot } from '@/mock/fixtures'
import { App } from './App'

beforeEach(() => {
  // A wide screen, so the list and the bot are both there.
  window.matchMedia = (query: string) =>
    ({ matches: query.includes('768'), media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
})

function open(path: string, mock = createMock({ delay: 0 }), served = EVERYTHING) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <ApiContext.Provider value={createApi(mock.fetch, 'http://zuis.test', served)}>
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[path]}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  return { mock, client }
}

const pressed = (name: string) => screen.getByRole('button', { name }).getAttribute('aria-pressed')

describe('the app on the mock', () => {
  it('renders values it does not know', async () => {
    open('/bots/odd', createMock({ delay: 0, bots: [makeBot('odd', 'paused', 'on_hold')] }))
    expect((await screen.findAllByText('paused')).length).toBeGreaterThan(0)
    expect(screen.getByText('zuis cannot tell whether the bot is ready.')).toBeTruthy()
  })

  it('switches a blocked bot to the Terminal and back once it is answered', async () => {
    open('/bots/planner')
    await screen.findByRole('group', { name: 'Keys' })
    expect(pressed('terminal')).toBe('true')
    fireEvent.click(screen.getByRole('button', { name: 'Send Enter key' }))
    await waitFor(() => expect(pressed('transcript')).toBe('true'))
  })

  it('sends a message only to an idle bot', async () => {
    const { mock } = open('/bots/docs-bot')
    const box = await screen.findByLabelText('Message')
    fireEvent.change(box, { target: { value: 'run the tests' } })
    fireEvent.keyDown(box, { key: 'Enter' })
    await waitFor(() => expect(mock.calls).toContain('POST /v1/bots/docs-bot/messages'))
    await waitFor(() => expect((box as HTMLTextAreaElement).value).toBe(''))
  })

  it('offers Continue and Start for a bot that is not running', async () => {
    open('/bots/helper')
    const go = await screen.findByRole('button', { name: 'Continue' })
    expect(go.hasAttribute('disabled')).toBe(true)
    expect(screen.getByRole('button', { name: 'Start' }).hasAttribute('disabled')).toBe(false)
  })

  it('makes a bot and starts it', async () => {
    const { mock } = open('/bots')
    fireEvent.click(await screen.findByRole('button', { name: 'Add bot' }))
    const dialog = screen.getByRole('dialog', { name: 'Add bot' })
    await within(dialog).findByRole('option', { name: 'claude (Claude Code)' })
    fireEvent.change(within(dialog).getByPlaceholderText('e.g. reviewer'), { target: { value: 'fresh' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Create' }))
    await waitFor(() => expect(mock.calls).toContain('POST /v1/bots/fresh/start'))
    expect(mock.bot('fresh').status).toBe('blocked')
  })

  it('leaves the page of a removed bot and forgets what was typed to it', async () => {
    localStorage.setItem('zuis-prompt-history:docs-bot', '["old"]')
    // The teams answer later than the list, so the list is shown anew in between.
    const mock = createMock({ delay: 0 })
    const slow = async (request: Request) => {
      if (request.url.endsWith('/v1/teams')) await new Promise((done) => setTimeout(done, 100))
      return mock.fetch(request)
    }
    open('/bots/docs-bot', { ...mock, fetch: slow })
    fireEvent.pointerDown(await screen.findByRole('button', { name: 'Bot menu' }), { button: 0 })
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Remove…' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Remove' }))
    await waitFor(() => expect(screen.getByText('Pick a bot from the list.')).toBeTruthy())
    expect(mock.calls).toContain('DELETE /v1/bots/docs-bot?force=true')
    expect(localStorage.getItem('zuis-prompt-history:docs-bot')).toBeNull()
  })

  it('adds a profile and deletes it, never getting the command back', async () => {
    const { mock } = open('/profiles')
    fireEvent.click(await screen.findByRole('button', { name: 'Add profile' }))
    const dialog = screen.getByRole('dialog', { name: 'Add profile' })
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'mine' } })
    fireEvent.change(within(dialog).getByLabelText(/^Command/), { target: { value: 'claude --flag' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save profile' }))
    const row = (await screen.findByText('mine')).closest('li')!
    const listed = await mock.fetch(new Request('http://zuis.test/v1/profiles'))
    expect(await listed.text()).not.toContain('claude --flag')
    fireEvent.click(within(row).getByRole('button', { name: 'Delete' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Delete' }))
    await waitFor(() => expect(screen.queryByText('mine')).toBeNull())
    expect(mock.calls).toContain('DELETE /v1/profiles/mine')
  })

  it('reads every page of the list', async () => {
    const many = Array.from({ length: 120 }, (_, i) => makeBot(`bot-${i}`, 'idle', 'ready'))
    open('/bots', createMock({ delay: 0, bots: many }))
    await waitFor(() => expect(screen.getAllByTestId('bot-row')).toHaveLength(120))
  })
})

describe('the app on what zuisd serves', () => {
  beforeEach(() => localStorage.clear())

  it('opens a bot on its transcript and never asks for teams', async () => {
    const { mock } = open('/bots/docs-bot', createMock({ delay: 0 }), ZUISD)
    await screen.findByText('Read the timeout from the config, please.')
    expect(pressed('transcript')).toBe('true')
    fireEvent.click(screen.getByRole('button', { name: 'Sessions' }))
    await waitFor(() => expect(mock.calls).toContain('GET /v1/bots/docs-bot/sessions'))
    expect(mock.calls.filter((c) => c.includes('teams'))).toEqual([])
  })

  it('keeps teams in the browser', async () => {
    const api = createApi(createMock({ delay: 0 }).fetch, 'http://zuis.test', ZUISD)
    expect((await api.teams()).teams).toEqual([])
    await api.putTeams({ version: 1, rev: 0, teams: [{ id: 't1', name: 'Docs', members: ['docs-bot'] }] })
    expect((await api.teams()).teams.map((t) => t.name)).toEqual(['Docs'])
  })
})

describe('a start that fails', () => {
  beforeEach(() => localStorage.clear())

  it('is told on the page of the bot that was just added', async () => {
    const mock = createMock({ delay: 0 })
    let answer = () => {}
    const held = new Promise<void>((ok) => (answer = ok))
    open('/bots', {
      ...mock,
      fetch: async (request: Request) => {
        if (!request.url.endsWith('/start')) return mock.fetch(request)
        await held
        const error = { code: 'start_failed', message: 'the agent exited while starting' }
        return new Response(JSON.stringify({ error }), { status: 502, headers: { 'Content-Type': 'application/json' } })
      },
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Add bot' }))
    const dialog = screen.getByRole('dialog', { name: 'Add bot' })
    fireEvent.change(within(dialog).getByLabelText(/^Name/), { target: { value: 'fresh' } })
    await within(dialog).findByRole('option', { name: /claude-yolo/ })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Create' }))
    const starting = await screen.findByRole('button', { name: 'Starting…' })
    expect((starting as HTMLButtonElement).disabled).toBe(true)
    answer()
    expect(await screen.findByText('the agent exited while starting')).toBeTruthy()
  })
})

describe('the transcript', () => {
  beforeEach(() => localStorage.clear())

  it('is still there after a look at the Terminal', async () => {
    open('/bots/docs-bot')
    await screen.findByText('Read the timeout from the config, please.')
    fireEvent.click(screen.getByRole('button', { name: 'terminal' }))
    fireEvent.click(screen.getByRole('button', { name: 'transcript' }))
    expect(await screen.findByText('Read the timeout from the config, please.')).toBeTruthy()
  })
})

describe('with no bot', () => {
  beforeEach(() => localStorage.clear())

  it.each([
    ['on a wide screen', true],
    ['on a phone', false],
  ])('offers to add one, once, %s', async (_, wide) => {
    window.matchMedia = (query: string) =>
      ({ matches: wide && query.includes('768'), media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
    open('/bots', createMock({ delay: 0, bots: [] }))
    await screen.findByText('Create a bot and zuis starts it for you.')
    // The button in words, not the icon of the list's bar.
    const offers = screen.getAllByRole('button', { name: 'Add bot' }).filter((b) => b.textContent === 'Add bot')
    expect(offers).toHaveLength(1)
    fireEvent.click(offers[0])
    expect(screen.getByRole('dialog', { name: 'Add bot' })).toBeTruthy()
  })
})

describe('labels', () => {
  beforeEach(() => localStorage.clear())

  it('names agents and sources in words', async () => {
    open('/profiles')
    expect((await screen.findAllByText('Claude Code')).length).toBeGreaterThan(0)
    expect(screen.getAllByText('built-in').length).toBeGreaterThan(0)
    expect(screen.queryByText('claude-code')).toBeNull()
  })
})

describe('the key bar', () => {
  beforeEach(() => localStorage.clear())

  it('sends Shift+Tab as BackTab', async () => {
    const sent: string[] = []
    const mock = createMock({ delay: 0 })
    open('/bots/docs-bot', {
      ...mock,
      fetch: async (request: Request) => {
        if (request.url.endsWith('/keys')) sent.push(await request.clone().text())
        return mock.fetch(request)
      },
    })
    fireEvent.click(await screen.findByRole('button', { name: 'terminal' }))
    fireEvent.click(screen.getByRole('button', { name: 'Send BackTab key' }))
    await waitFor(() => expect(sent.map((body) => JSON.parse(body).keys)).toEqual([['BackTab']]))
  })
})

describe('picking a session', () => {
  const older = /Check the sample module/
  const starts = (calls: string[]) => calls.filter((c) => /\/(stop|start)$/.test(c))

  // On a phone, where the list is a sheet of its own.
  beforeEach(() => {
    window.matchMedia = (query: string) =>
      ({ matches: false, media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
  })

  it('asks first on a running bot, then stops it and starts that session', async () => {
    const { mock } = open('/bots/docs-bot')
    fireEvent.click(await screen.findByRole('button', { name: 'Sessions' }))
    const picker = await screen.findByRole('dialog', { name: 'Sessions' })
    expect(within(picker).getByTestId('session-id').textContent).toBe('session-docs-bot-2')
    fireEvent.click(await within(picker).findByRole('button', { name: older }))
    expect(screen.queryByRole('dialog', { name: 'Sessions' })).toBeNull()
    expect(starts(mock.calls)).toEqual([])
    fireEvent.click(await screen.findByRole('button', { name: 'Switch' }))
    await waitFor(() => expect(mock.bot('docs-bot').agent_session).toBe('session-docs-bot-1'))
    expect(starts(mock.calls)).toEqual(['POST /v1/bots/docs-bot/stop', 'POST /v1/bots/docs-bot/start'])
  })

  it('starts a stopped bot on it at once', async () => {
    const mock = createMock({ delay: 0 })
    Object.assign(mock.bot('docs-bot'), { status: 'stopped', reason: 'stopped' })
    open('/bots/docs-bot', mock)
    fireEvent.click(await screen.findByRole('button', { name: 'Sessions' }))
    fireEvent.click(await screen.findByRole('button', { name: older }))
    expect(screen.queryByRole('button', { name: 'Switch' })).toBeNull()
    await waitFor(() => expect(starts(mock.calls)).toEqual(['POST /v1/bots/docs-bot/start']))
    expect(mock.bot('docs-bot').agent_session).toBe('session-docs-bot-1')
  })

  it('leaves the active one alone', async () => {
    const { mock } = open('/bots/docs-bot')
    fireEvent.click(await screen.findByRole('button', { name: 'Sessions' }))
    fireEvent.click(await screen.findByRole('button', { name: /Review the retry change/ }))
    expect(screen.queryByRole('button', { name: 'Switch' })).toBeNull()
    expect(starts(mock.calls)).toEqual([])
  })

  it('takes no second pick while one is under way, and says why a start failed', async () => {
    const mock = createMock({ delay: 0 })
    Object.assign(mock.bot('docs-bot'), { status: 'stopped', reason: 'stopped' })
    let answer = () => {}
    const held = new Promise<void>((ok) => (answer = ok))
    open('/bots/docs-bot', {
      ...mock,
      fetch: async (request: Request) => {
        if (!request.url.endsWith('/start')) return mock.fetch(request)
        await held
        const error = { code: 'start_failed', message: 'the agent exited while starting' }
        return new Response(JSON.stringify({ error }), { status: 502, headers: { 'Content-Type': 'application/json' } })
      },
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Sessions' }))
    fireEvent.click(await screen.findByRole('button', { name: older }))
    await screen.findByRole('button', { name: 'Starting…' })
    fireEvent.click(screen.getByRole('button', { name: 'Sessions' }))
    expect(((await screen.findByRole('button', { name: older })) as HTMLButtonElement).disabled).toBe(true)
    answer()
    expect(await screen.findByText('the agent exited while starting')).toBeTruthy()
  })
})

describe('code in a transcript', () => {
  const blocks = async (fence: string, code: string) => {
    const mock = createMock({ delay: 0 })
    const turns = [{ role: 'agent', timestamp: null, text: '```' + fence + '\n' + code + '\n```', tools: [] }]
    open('/bots/docs-bot', {
      ...mock,
      fetch: async (request: Request) =>
        request.url.includes('/transcript')
          ? new Response(JSON.stringify({ session_id: 's', total: 1, turns }), { headers: { 'Content-Type': 'application/json' } })
          : mock.fetch(request),
    })
    return waitFor(() => {
      const found = screen.getByTestId('transcript').querySelectorAll('pre .token.keyword')
      expect(found.length, screen.getByTestId('transcript').innerHTML).toBeGreaterThan(0)
      return [...found].map((t) => t.textContent)
    })
  }

  it('is coloured, also in a language that is loaded when first met', async () => {
    expect(await blocks('rust', 'let x = 1;')).toContain('let')
    cleanup()
    expect(await blocks('bash', 'if true; then echo; fi')).toContain('then')
  })
})
