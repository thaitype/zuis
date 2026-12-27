import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import type { BotInfo } from '@/api/types'
import { RemovedToast } from '@/components/RemovedToast'
import { showRemoved } from '@/lib/removedNotice'
import { makeDockerBot } from '@/mock/fixtures'
import { createMock } from '@/mock/server'
import { App } from './App'

let wide = true
beforeEach(() => {
  wide = true
  localStorage.clear()
  window.matchMedia = (query: string) =>
    ({ matches: wide && query.includes('768'), media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
})
afterEach(() => showRemoved(null))

function open(
  path: string,
  wrap: (fetch: (r: Request) => Promise<Response>) => (r: Request) => Promise<Response> = (f) => f,
  bots?: BotInfo[],
) {
  const mock = createMock({ delay: 0, bots })
  render(
    <ApiContext.Provider value={createApi(wrap(mock.fetch), 'http://zuis.test', EVERYTHING)}>
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter initialEntries={[path]}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  return mock
}

const chip = () => screen.findByTestId('runtime-chip')
async function details() {
  fireEvent.click(await chip())
  return await screen.findByRole('dialog', { name: /details$/ })
}
const rows = (dialog: HTMLElement) =>
  Object.fromEntries([...dialog.querySelectorAll('dt')].map((dt) => [dt.textContent, dt.nextElementSibling!.textContent]))

describe('the runtime of a bot, on its page', () => {
  it('is a chip in the header that opens the details', async () => {
    open('/bots/sandbox-bot')
    expect((await chip()).textContent).toBe('docker · sandboxed')
    expect((await chip()).title).toBe('docker · sandboxed · details')
  })

  it('is told in the details of a docker bot, with its volume', async () => {
    open('/bots/sandbox-bot')
    const dialog = await details()
    const shown = rows(dialog)
    expect(shown.Runtime).toBe('docker')
    expect(shown.Sandboxed).toBe('yesIts own container: it sees only its volume.')
    expect(dialog.querySelector('dd span.text-status-idle, dd span.text-status-working')).toBeNull()
    expect(shown['Runs as']).toBe('uid 1000Not the same OS user as zuis')
    expect(shown.Volume).toMatch(/^zuis-box-[0-9a-f]{8}$/)
    expect(shown.Home).toBe('/home/zuis/.zuis/node/bots/sandbox-bot')
  })

  it('is told in the details of a local bot, with no volume', async () => {
    open('/bots/docs-bot')
    expect((await chip()).textContent).toBe('local · not sandboxed')
    const dialog = await details()
    const shown = rows(dialog)
    expect(dialog.querySelector('dd span.text-status-working')?.textContent).toBe('no')
    expect(shown.Runtime).toBe('local')
    expect(shown.Sandboxed).toBe('noIt shares this machine and the OS user of zuis.')
    expect(shown['Runs as']).toBe('uid 1000The same OS user as zuis')
    expect('Volume' in shown).toBe(false)
  })

  it('says the user is unknown, and why, when zuis could not tell it from the image', async () => {
    open('/bots/fresh-box', undefined, [makeDockerBot('fresh-box', 'created', 'created')])
    const shown = rows(await details())
    expect(shown['Runs as']).toBe('unknownzuis could not tell the user from the image')
    expect(shown.Volume).toMatch(/^zuis-box-/)
  })

  it('is only a shield with a name on a phone', async () => {
    wide = false
    open('/bots/sandbox-bot')
    const button = await chip()
    expect(button.getAttribute('aria-label')).toBe('docker · sandboxed')
    fireEvent.click(button)
    expect(await screen.findByRole('dialog', { name: 'sandbox-bot details' })).toBeTruthy()
  })
})

describe('a bot that is gone, on its page', () => {
  it('says what was removed, cannot start, and offers Remove', async () => {
    open('/bots/lost-bot')
    expect(await screen.findByText('Its volume was removed outside zuis.')).toBeTruthy()
    expect(screen.getByText(/zuis does not make an empty one in its place/)).toBeTruthy()
    const dock = within(screen.getByTestId('composer-dock'))
    expect(dock.getByText(/It cannot start: its volume/).textContent).toMatch(/zuis-box-[0-9a-f]{8} is gone\.$/)
    expect((dock.getByRole('button', { name: 'Start' }) as HTMLButtonElement).disabled).toBe(true)
    expect((dock.getByRole('button', { name: 'Continue' }) as HTMLButtonElement).disabled).toBe(true)
    expect(dock.getByRole('button', { name: 'Remove…' })).toBeTruthy()
    expect(document.querySelector('header .status-tag')?.textContent).toBe('gone')
  })

  it('names a container that is gone, and not the volume', async () => {
    const mock = createMock({ delay: 0 })
    mock.bot('lost-bot').missing = 'container'
    render(
      <ApiContext.Provider value={createApi(mock.fetch, 'http://zuis.test', EVERYTHING)}>
        <QueryClientProvider client={new QueryClient()}>
          <MemoryRouter initialEntries={['/bots/lost-bot']}>
            <App />
          </MemoryRouter>
        </QueryClientProvider>
      </ApiContext.Provider>,
    )
    expect(await screen.findByText('Its container was removed outside zuis.')).toBeTruthy()
    expect(screen.getByText('It cannot start: its container is gone.')).toBeTruthy()
  })

  it('is removed from the list, and the toast says its volume was already gone', async () => {
    open('/bots/lost-bot')
    fireEvent.click(await within(await screen.findByTestId('composer-dock')).findByRole('button', { name: 'Remove…' }))
    const confirm = within(await screen.findByRole('alertdialog', { name: 'Remove lost-bot?' }))
    expect(confirm.getByText(/is already gone\.$/)).toBeTruthy()
    fireEvent.click(confirm.getByRole('button', { name: 'Remove' }))
    const toast = await screen.findByRole('status')
    expect(toast.textContent).toMatch(/^lost-bot is removed\. Its volume zuis-box-[0-9a-f]{8} was already gone\.Dismiss$/)
  })

  it('shows the answer of a start that is refused, when the list did not know yet', async () => {
    open('/bots/old-scraper', (fetch) => (request) =>
      new URL(request.url).pathname === '/v1/bots/old-scraper/start'
        ? Promise.resolve(
            new Response(JSON.stringify({ error: { code: 'runtime_gone', message: 'Its volume was removed outside zuis.', retry_safe: false } }), {
              status: 409,
              headers: { 'Content-Type': 'application/json' },
            }),
          )
        : fetch(request),
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Start' }))
    expect((await screen.findByRole('alert')).textContent).toBe('Its volume was removed outside zuis.')
  })
})

describe('Remove, for a bot with a volume', () => {
  it('says that the volume is kept, and afterwards names it until it is dismissed', async () => {
    const mock = open('/bots/sandbox-bot')
    const volume = (await chip()) && mock.bot('sandbox-bot').volume!
    fireEvent.keyDown(await screen.findByRole('button', { name: 'Bot menu' }), { key: 'Enter' })
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Remove…' }))
    const confirm = within(await screen.findByRole('alertdialog', { name: 'Remove sandbox-bot?' }))
    expect(confirm.getByText(`zuis stops sandbox-bot and removes it from the list, with its container. Its volume ${volume} is kept, with the home folder in it.`)).toBeTruthy()
    fireEvent.click(confirm.getByRole('button', { name: 'Remove' }))
    const toast = await screen.findByRole('status')
    expect(toast.textContent).toBe(`sandbox-bot is removed. Its volume ${volume} is kept.Dismiss`)
    expect(screen.queryByRole('link', { name: 'sandbox-bot' })).toBeNull()
    fireEvent.click(within(toast).getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('says nothing more for a local bot', async () => {
    open('/bots/docs-bot')
    fireEvent.keyDown(await screen.findByRole('button', { name: 'Bot menu' }), { key: 'Enter' })
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Remove…' }))
    const confirm = within(await screen.findByRole('alertdialog', { name: 'Remove docs-bot?' }))
    expect(confirm.getByText('zuis stops docs-bot and removes it from the list. Its home folder is not deleted.')).toBeTruthy()
    fireEvent.click(confirm.getByRole('button', { name: 'Remove' }))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Bot menu' })).toBeNull())
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('is not hidden by a timer: the name of a volume stays until it is dismissed', () => {
    vi.useFakeTimers()
    try {
      render(<RemovedToast />)
      act(() => showRemoved({ bot: 'x', volume: 'zuis-box-0123abcd', kept: true }))
      expect(screen.getByRole('status').textContent).toContain('zuis-box-0123abcd')
      act(() => void vi.advanceTimersByTime(10 * 60_000))
      expect(screen.getByRole('status').textContent).toContain('zuis-box-0123abcd')
    } finally {
      vi.useRealTimers()
    }
  })
})
