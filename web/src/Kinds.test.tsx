import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import { makeBot } from '@/mock/fixtures'
import { createMock } from '@/mock/server'
import { App } from './App'

beforeEach(() => {
  localStorage.clear()
  window.matchMedia = (query: string) =>
    ({ matches: query.includes('768'), media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
})

function open(path: string, fetch = createMock({ delay: 0 }).fetch) {
  render(
    <ApiContext.Provider value={createApi(fetch, 'http://zuis.test', EVERYTHING)}>
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter initialEntries={[path]}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
}

const row = async (name: string) => (await screen.findAllByTestId('bot-row')).find((r) => r.textContent.startsWith(name, 1))!

/** A mock whose transcript route answers as given. */
function transcriptAnswers(status: number, body: unknown) {
  const mock = createMock({ delay: 0 })
  return (request: Request) =>
    new URL(request.url).pathname.endsWith('/transcript')
      ? Promise.resolve(new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } }))
      : mock.fetch(request)
}

describe('the kind of a bot', () => {
  it('is named in its row of the list, and in its details', async () => {
    localStorage.setItem('zuis-bots-show-profile', '1')
    open('/bots/scout')
    // The line under the name is the profile; the kind of agent is in the tooltip and the details.
    await waitFor(async () => expect((await row('scout')).textContent).toContain('grok'))
    expect((await row('scout')).textContent).not.toContain('Grok')
    expect((await row('scout')).title).toContain('Grok')
    expect((await row('docs-bot')).textContent).toContain('claude')
    expect((await row('docs-bot')).title).toContain('Claude Code')
    fireEvent.keyDown(screen.getByRole('button', { name: 'Bot menu' }), { key: 'Enter' })
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Details' }))
    expect(within(screen.getByRole('dialog')).getByText('grok · Grok')).toBeTruthy()
  })

  it('follows from the profile picked for a new bot', async () => {
    localStorage.setItem('zuis-bots-show-profile', '1')
    open('/bots')
    fireEvent.click(await screen.findByRole('button', { name: 'Add bot' }))
    const dialog = screen.getByRole('dialog', { name: 'Add bot' })
    await within(dialog).findByRole('option', { name: 'grok (Grok)' })
    fireEvent.change(within(dialog).getByLabelText(/^Profile/), { target: { value: 'grok' } })
    fireEvent.change(within(dialog).getByPlaceholderText('e.g. reviewer'), { target: { value: 'fresh' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Create' }))
    await waitFor(async () => expect((await row('fresh')).textContent).toContain('grok'))
    expect((await row('fresh')).title).toContain('Grok')
  })

  it('can be picked for a new profile', async () => {
    open('/profiles')
    fireEvent.click(await screen.findByRole('button', { name: /add profile/i }))
    const dialog = screen.getByRole('dialog')
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'grok-plan' } })
    fireEvent.change(within(dialog).getByLabelText('Agent'), { target: { value: 'grok' } })
    fireEvent.change(within(dialog).getByLabelText(/^Command/), { target: { value: 'grok --minimal' } })
    fireEvent.submit(within(dialog).getByLabelText('Name').closest('form')!)
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(await screen.findByText('grok-plan')).toBeTruthy()
  })
})

describe('the transcript of a Grok bot', () => {
  it('shows what was said and the tools used', async () => {
    open('/bots/scout')
    expect(await screen.findByText('List the open items in the notes.')).toBeTruthy()
    expect(screen.getByText('Two items are open.')).toBeTruthy()
    expect(screen.getByRole('button', { name: /read_file/ })).toBeTruthy()
  })

  it('shows a turn of a role it does not know as plain text', async () => {
    const turns = [{ role: 'gap', timestamp: null, text: 'One item could not be read.', tools: [] }]
    open('/bots/scout', transcriptAnswers(200, { session_id: 's', total: 1, turns }))
    expect(await screen.findByText('One item could not be read.')).toBeTruthy()
  })

  const answered = (code: string, message: string) => ({ error: { code, message, retry_safe: false } })

  it.each(['docs-bot', 'scout'])('says why when the conversation of %s cannot be read', async (name) => {
    open(`/bots/${name}`, transcriptAnswers(422, answered('transcript_unreadable', 'the session store cannot be read')))
    expect(await screen.findByText('the session store cannot be read')).toBeTruthy()
    expect(screen.queryByText('Nothing here yet.')).toBeNull()
  })

  it('says there is nothing where zuis reads no transcript of the kind', async () => {
    open('/bots/scout', transcriptAnswers(422, answered('unsupported', 'no transcript of this kind')))
    expect(await screen.findByText('Nothing here yet.')).toBeTruthy()
    expect(screen.queryByText('no transcript of this kind')).toBeNull()
  })
})

describe('a key the agent does not take', () => {
  it('is told in the words zuisd gave for this kind', async () => {
    const mock = createMock({ delay: 0, bots: [makeBot('scout', 'idle', 'ready', { kind: 'grok', profile: 'grok' })] })
    const message = 'scout: Ctrl+Z would undo in Grok'
    open('/bots/scout', (request: Request) =>
      request.url.endsWith('/keys')
        ? Promise.resolve(new Response(JSON.stringify({ error: { code: 'key_not_allowed', message, retry_safe: false } }), { status: 409 }))
        : mock.fetch(request),
    )
    fireEvent.click(await screen.findByRole('button', { name: 'terminal' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Toggle keyboard capture' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Send Enter key' }))
    expect(await screen.findByText(message)).toBeTruthy()
  })
})

describe('a send that takes long', () => {
  it('leaves what was typed meanwhile in the box', async () => {
    const mock = createMock({ delay: 0 })
    let answer = () => {}
    const held = new Promise<void>((ok) => (answer = ok))
    // As `/new` to Grok, after which zuisd asks which conversation it is in.
    open('/bots/scout', async (request: Request) => {
      if (request.url.endsWith('/messages')) await held
      return mock.fetch(request)
    })
    const box = await screen.findByLabelText<HTMLTextAreaElement>('Message')
    fireEvent.change(box, { target: { value: '/new' } })
    fireEvent.keyDown(box, { key: 'Enter' })
    fireEvent.change(box, { target: { value: '/newand then this' } })
    answer()
    await waitFor(() => expect(box.value).toBe('and then this'))
  })
})

describe('a dialog opened from a menu', () => {
  it.each([
    ['Bot menu', 'Details'],
    ['More', 'History'],
  ])('takes the focus, so Escape closes it: %s, %s', async (menu, item) => {
    open('/bots/docs-bot')
    const button = await screen.findByRole('button', { name: menu })
    button.focus()
    fireEvent.keyDown(button, { key: 'Enter' })
    fireEvent.click(await screen.findByRole('menuitem', { name: item }))
    const dialog = await screen.findByRole('dialog')
    // The menu gives the focus back to its button a moment after it closes.
    await new Promise((ok) => setTimeout(ok, 50))
    expect(dialog.contains(document.activeElement)).toBe(true)
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(document.activeElement).toBe(button)
  })
})
