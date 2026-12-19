import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import { createApi } from '@/api/client'
import { ApiContext } from '@/api/context'
import type { Turn } from '@/api/types'
import { createMock } from '@/mock/server'
import { App } from './App'

beforeEach(() => {
  window.matchMedia = (query: string) =>
    ({ matches: query.includes('768'), media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
})

const said = (i: number): Turn => ({ role: i % 2 ? 'agent' : 'human', timestamp: null, text: `turn ${i}.`, tools: [] })

describe('more turns than one window between two reads', () => {
  it('asks for the ones between, again if that fails, and shows all in order', async () => {
    const mock = createMock({ delay: 0 })
    const turns = Array.from({ length: 10 }, (_, i) => said(i))
    const asked: string[] = []
    let failures = 1
    const fetch = async (request: Request) => {
      const url = new URL(request.url)
      if (!url.pathname.endsWith('/transcript')) return mock.fetch(request)
      const since = url.searchParams.get('since')
      if (since !== null) {
        asked.push(since)
        if (failures-- > 0) return new Response('{}', { status: 502 })
      }
      const offset = Number(url.searchParams.get('offset') ?? 0)
      const end = turns.length - offset
      const start = since !== null ? Number(since) : Math.max(0, end - Number(url.searchParams.get('limit')))
      return new Response(JSON.stringify({ session_id: 's', total: turns.length, turns: turns.slice(start, end) }), {
        headers: { 'Content-Type': 'application/json' },
      })
    }
    render(
      <ApiContext.Provider value={createApi(fetch, 'http://zuis.test')}>
        <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
          <MemoryRouter initialEntries={['/bots/docs-bot']}>
            <App />
          </MemoryRouter>
        </QueryClientProvider>
      </ApiContext.Provider>,
    )
    await screen.findByText('turn 9.')
    for (let i = 10; i < 195; i++) turns.push(said(i))
    const shown = () => screen.getByTestId('transcript').textContent.match(/turn \d+\./g) ?? []
    await waitFor(() => expect(shown()).toEqual(turns.map((t) => t.text)), { timeout: 8000 })
    expect(asked).toEqual(['9', '9'])
  }, 15_000)
})

describe('the thinking of an agent', () => {
  it('is not shown, on a turn with text or one with tool calls only', async () => {
    const mock = createMock({ delay: 0 })
    const tool = { id: 't', name: 'Read', input: {}, result: null, is_task: false, is_error: false }
    const turns: Turn[] = [
      { role: 'agent', timestamp: null, thinking: 'first secret', text: 'An answer.', tools: [] },
      { role: 'agent', timestamp: null, thinking: 'second secret', text: null, tools: [tool] },
    ]
    const fetch = async (request: Request) =>
      request.url.includes('/transcript')
        ? new Response(JSON.stringify({ session_id: 's', total: 2, turns }), { headers: { 'Content-Type': 'application/json' } })
        : mock.fetch(request)
    render(
      <ApiContext.Provider value={createApi(fetch, 'http://zuis.test')}>
        <QueryClientProvider client={new QueryClient()}>
          <MemoryRouter initialEntries={['/bots/docs-bot']}>
            <App />
          </MemoryRouter>
        </QueryClientProvider>
      </ApiContext.Provider>,
    )
    await screen.findByText('An answer.')
    expect(screen.getByTestId('transcript').textContent).not.toMatch(/thinking|secret/i)
  })
})
