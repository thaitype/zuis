import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import type { RuntimeInfo } from '@/api/types'
import { createMock, type MockOptions } from '@/mock/server'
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

const LOCAL: RuntimeInfo = { name: 'local', available: true, sandboxed: false, run_as: { uid: 1000, same_user: true, user_namespace: 'none' } }
const down = (reason: string): RuntimeInfo[] => [
  LOCAL,
  { name: 'docker', available: false, reason, sandboxed: true, run_as: { uid: null, same_user: null, user_namespace: 'none' } },
]

async function opened(options: MockOptions = {}, wrap: (fetch: (r: Request) => Promise<Response>) => (r: Request) => Promise<Response> = (f) => f) {
  const mock = createMock({ delay: 0, ...options })
  render(
    <ApiContext.Provider value={createApi(wrap(mock.fetch), 'http://zuis.test', EVERYTHING)}>
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter initialEntries={['/bots']}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  fireEvent.click(await screen.findByRole('button', { name: 'Add bot' }))
  const dialog = within(await screen.findByRole('dialog', { name: 'Add bot' }))
  const radio = (name: string) => dialog.getByRole('radio', { name: new RegExp(`^${name}`) })
  const name = (value: string) => fireEvent.change(dialog.getByPlaceholderText('e.g. reviewer'), { target: { value } })
  return { mock, dialog, radio, name }
}

describe('the runtime in the Add bot dialog', () => {
  it('is Local at first, with a warning that it is not sandboxed', async () => {
    const { dialog, radio } = await opened()
    await waitFor(() => expect(radio('Docker').getAttribute('aria-disabled')).toBe('false'))
    expect(radio('Local').getAttribute('aria-checked')).toBe('true')
    expect(radio('Docker').getAttribute('aria-checked')).toBe('false')
    expect(dialog.getByRole('note').textContent).toContain('Not sandboxed.')
    expect(dialog.getByRole('note').textContent).toContain('You can still create it.')
  })

  it('makes a Docker bot when Docker is picked, and says what Remove keeps', async () => {
    const { dialog, radio, name, mock } = await opened()
    await waitFor(() => expect(radio('Docker').getAttribute('aria-disabled')).toBe('false'))
    expect(radio('Docker').textContent).toContain('In its own container. It sees only its own volume.')
    fireEvent.click(radio('Docker'))
    expect(radio('Docker').getAttribute('aria-checked')).toBe('true')
    expect(dialog.queryByRole('note')).toBeNull()
    expect(dialog.getByText('Its home is inside the container. Removing the bot keeps its volume.')).toBeTruthy()
    name('boxed')
    fireEvent.click(dialog.getByRole('button', { name: 'Create' }))
    await waitFor(() => expect(mock.bot('boxed').runtime).toBe('docker'))
    expect(mock.bot('boxed').sandboxed).toBe(true)
  })

  it('makes a local bot when Local is left as it is', async () => {
    const { dialog, name, mock, radio } = await opened()
    await waitFor(() => expect(radio('Docker').getAttribute('aria-disabled')).toBe('false'))
    name('plain')
    fireEvent.click(dialog.getByRole('button', { name: 'Create' }))
    await waitFor(() => expect(mock.bot('plain').runtime).toBe('local'))
  })

  it('moves between the two with the arrow keys', async () => {
    const { radio } = await opened()
    await waitFor(() => expect(radio('Docker').getAttribute('aria-disabled')).toBe('false'))
    fireEvent.keyDown(radio('Local'), { key: 'ArrowDown' })
    expect(radio('Docker').getAttribute('aria-checked')).toBe('true')
    fireEvent.keyDown(radio('Docker'), { key: 'ArrowUp' })
    expect(radio('Local').getAttribute('aria-checked')).toBe('true')
  })

  it('cannot be Docker when Docker says why not, and the reason is shown whole', async () => {
    const reason = 'the image registry.example.test/team/zuis-runtime-with-claude-and-grok:2026-12-26-nightly-build-0042 is not on this host'
    const { dialog, radio, name, mock } = await opened({ runtimes: down(reason) })
    await waitFor(() => expect(radio('Docker').textContent).toContain('Not available: '))
    expect(radio('Docker').textContent).toContain(reason)
    expect(radio('Docker').getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(radio('Docker'))
    fireEvent.keyDown(radio('Local'), { key: 'ArrowDown' })
    expect(radio('Local').getAttribute('aria-checked')).toBe('true')
    name('stays-local')
    fireEvent.click(dialog.getByRole('button', { name: 'Create' }))
    await waitFor(() => expect(mock.bot('stays-local').runtime).toBe('local'))
  })

  it('sets the name of the variable apart in the reason', async () => {
    const { radio } = await opened({ runtimes: down('ZUIS_DOCKER_IMAGE is not set') })
    await waitFor(() => expect(radio('Docker').querySelector('code')?.textContent).toBe('ZUIS_DOCKER_IMAGE'))
  })

  it('says it is checking while it waits, and Local can be made meanwhile', async () => {
    let release = () => {}
    const held = new Promise<void>((ok) => (release = ok))
    const { dialog, radio, name, mock } = await opened({}, (fetch) => async (request) => {
      if (new URL(request.url).pathname === '/v1/runtimes') await held
      return fetch(request)
    })
    expect(radio('Docker').textContent).toContain('Checking whether Docker is available…')
    expect(radio('Docker').getAttribute('aria-disabled')).toBe('true')
    name('quick')
    fireEvent.click(dialog.getByRole('button', { name: 'Create' }))
    await waitFor(() => expect(mock.bot('quick').runtime).toBe('local'))
    release()
  })

  it('says it could not check, and asks again on Retry', async () => {
    const { dialog, radio, mock } = await opened({}, (fetch) => (request) => fetch(request))
    await waitFor(() => expect(radio('Docker').getAttribute('aria-disabled')).toBe('false'))
    mock.failRuntimes(500)
    // Another dialog, opened while zuisd cannot answer.
    fireEvent.click(dialog.getByRole('button', { name: 'Cancel' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Add bot' }))
    const again = within(await screen.findByRole('dialog', { name: 'Add bot' }))
    await again.findByText(/Could not check the runtimes\./)
    const docker = again.getByRole('radio', { name: /^Docker/ })
    expect(docker.textContent).toContain('Not checked.')
    expect(docker.getAttribute('aria-disabled')).toBe('true')
    mock.failRuntimes(null)
    fireEvent.click(again.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(docker.getAttribute('aria-disabled')).toBe('false'))
    expect(again.queryByText(/Could not check the runtimes\./)).toBeNull()
  })

  it('stays open with the reason when Docker stopped answering after the check, and then offers Local only', async () => {
    const { dialog, radio, name, mock } = await opened()
    await waitFor(() => expect(radio('Docker').getAttribute('aria-disabled')).toBe('false'))
    fireEvent.click(radio('Docker'))
    mock.setRuntimes(down('Docker does not answer'))
    name('late')
    fireEvent.click(dialog.getByRole('button', { name: 'Create' }))
    expect((await dialog.findByRole('alert')).textContent).toBe('Docker is not available now: Docker does not answer')
    expect(() => mock.bot('late')).toThrow()
    await waitFor(() => expect(radio('Docker').getAttribute('aria-disabled')).toBe('true'))
    expect(radio('Local').getAttribute('aria-checked')).toBe('true')
    expect(screen.getByRole('dialog', { name: 'Add bot' })).toBeTruthy()
  })
})
