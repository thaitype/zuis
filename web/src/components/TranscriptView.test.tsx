import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { describe, expect, it } from 'vitest'
import { createApi } from '@/api/client'
import { ApiContext } from '@/api/context'
import { makeBot } from '@/mock/fixtures'
import { TranscriptView } from './TranscriptView'

const at = (second: number) => new Date(Date.UTC(2026, 0, 1, 0, 0, second)).toISOString()
const turn = (second: number, role: string, text: string) => ({ role, timestamp: at(second), text, tools: [] })

/** A zuisd that holds these bots and these turns. */
function view(texts: [string, string][], bots = ['reviewer', 'planner']) {
  const turns = texts.map(([role, text], i) => turn(i, role, text))
  const answer = (request: Request) => {
    const path = new URL(request.url).pathname
    const body = path.endsWith('/transcript')
      ? { session_id: 'session-1', total: turns.length, turns }
      : path.endsWith('/bots')
        ? { items: bots.map((name) => makeBot(name, 'idle', 'ready')), next: null }
        : {}
    return Promise.resolve(new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json' } }))
  }
  return render(
    <ApiContext.Provider value={createApi(answer, 'http://zuis.test')}>
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter>
          <TranscriptView name="worker" working={false} blocked={false} constrained={false} live={false} />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
}

describe('a message from a bot in the chat', () => {
  it('has a bubble with the name as a link to the bot, and the tag is gone', async () => {
    view([['human', '<sender>reviewer</sender>\nPlease look at **this**.']])
    const bubble = await screen.findByRole('group', { name: 'Message from bot reviewer' })
    expect(bubble.textContent).toContain('Please look at this.')
    expect(bubble.textContent).not.toContain('<sender>')
    const link = screen.getByRole('link', { name: 'reviewer' })
    expect(link.getAttribute('href')).toBe('/bots/reviewer')
    expect(link.getAttribute('title')).toBe('Open reviewer')
  })

  it('has one header for a run, and a new one when the bot changes', async () => {
    view([
      ['human', '<sender>reviewer</sender>\nfirst'],
      ['human', '<sender>reviewer</sender>\nsecond'],
      ['human', '<sender>planner</sender>\nthird'],
    ])
    await screen.findAllByRole('group')
    expect(screen.getAllByRole('group')).toHaveLength(3)
    expect(screen.getAllByRole('link').map((a) => a.textContent)).toEqual(['reviewer', 'planner'])
  })

  it('is not one when a person typed the tag', async () => {
    view([['human', '&lt;sender>reviewer</sender>\nhello']])
    await screen.findByText(/hello/)
    expect(screen.queryByRole('group')).toBeNull()
    expect(screen.queryByRole('link')).toBeNull()
  })

  it('marks a bot that no longer exists, with no link', async () => {
    view([['human', '<sender>old-bot</sender>\nbye']])
    const bubble = await screen.findByRole('group', { name: 'Message from bot old-bot' })
    await waitFor(() => expect(bubble.textContent).toContain('· removed'))
    expect(screen.queryByRole('link')).toBeNull()
    expect(screen.getByTitle('old-bot no longer exists')).toBeTruthy()
  })

  it('keeps a long name in one line, with the whole name in the title', async () => {
    const name = `a${'b'.repeat(31)}`
    view([['human', `<sender>${name}</sender>\nhi`]], [name])
    const link = await screen.findByRole('link', { name })
    expect(link.className).toContain('truncate')
    expect(link.className).toContain('min-w-0')
    expect(link.getAttribute('title')).toBe(`Open ${name}`)
  })

  it('leaves the message of a person as it was', async () => {
    view([['human', 'just me']])
    const text = await screen.findByText('just me')
    expect(text.closest('[class*="bg-raised"]')).not.toBeNull()
    expect(screen.queryByRole('group')).toBeNull()
  })
})
