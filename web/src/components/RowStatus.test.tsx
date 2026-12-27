import { render } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { describe, expect, it } from 'vitest'
import { createApi } from '@/api/client'
import { ApiContext } from '@/api/context'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { makeBot } from '@/mock/fixtures'
import { createMock } from '@/mock/server'
import { BotList } from './BotList'

function row(status: string) {
  localStorage.setItem('zuis-bots-group-by-team', '0')
  const { container } = render(
    <ApiContext.Provider value={createApi(createMock({ delay: 0 }).fetch, 'http://zuis.test')}>
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter>
          <BotList bots={[makeBot('helper', status, 'ready')]} loading={false} none={false} onAdd={() => {}} onManage={() => {}} />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  const el = container.querySelector<HTMLElement>('[data-testid=bot-row]')!
  return {
    status: el.dataset.status,
    dot: el.querySelector('.status-dot') !== null,
    tag: el.querySelector('.status-tag')?.textContent ?? null,
    faded: el.classList.contains('opacity-62'),
    word: el.querySelector('.sr-only')!.textContent,
    title: el.title,
  }
}

const quiet = { dot: false, tag: null }

describe('the status of a list row', () => {
  it.each([
    ['blocked', { dot: true, tag: 'blocked', faded: false }],
    ['working', { dot: true, tag: null, faded: false }],
    ['unknown', { dot: true, tag: null, faded: false }],
    ['created', { dot: true, tag: null, faded: false }],
    ['idle', { ...quiet, faded: false }],
    ['stopped', { ...quiet, faded: true }],
  ])('%s', (status, expected) => {
    // The tooltip carries what the lines under the name would say, for a list that hides them.
    expect(row(status)).toEqual({ ...expected, status, word: status, title: `${status} · ready · Claude Code · local · not sandboxed` })
  })

  it('shows a status it does not know as unknown, with its own word', () => {
    expect(row('paused')).toEqual({ status: 'unknown', dot: true, tag: null, faded: false, word: 'paused', title: 'paused · ready · Claude Code · local · not sandboxed' })
  })
})
