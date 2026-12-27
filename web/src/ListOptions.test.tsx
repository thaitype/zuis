import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import type { BotInfo } from '@/api/types'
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

function open(bots?: BotInfo[]) {
  return render(
    <ApiContext.Provider value={createApi(createMock({ delay: 0, bots }).fetch, 'http://zuis.test', EVERYTHING)}>
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter initialEntries={['/bots']}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
}

const row = async (name: string) => (await screen.findAllByTestId('bot-row')).find((r) => r.textContent.startsWith(name, 1))!
async function options() {
  await screen.findAllByTestId('bot-row')
  fireEvent.keyDown(screen.getByRole('button', { name: 'List options' }), { key: 'Enter' })
  await screen.findByRole('menu', { name: 'List options' })
  return (name: string) => screen.getByRole('menuitemcheckbox', { name })
}

describe('the options of the bot list', () => {
  it('are one menu: three switches, a line, and Manage teams', async () => {
    open()
    await options()
    const menu = within(screen.getByRole('menu', { name: 'List options' }))
    expect(menu.getAllByRole('menuitemcheckbox').map((i) => i.textContent)).toEqual(['Group by team', 'Show profile', 'Show runtime'])
    expect(menu.getByRole('menuitem', { name: 'Manage teams…' })).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Group by team' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Manage teams' })).toBeNull()
  })

  it('show teams grouped, and no profile or runtime line, until asked', async () => {
    open()
    const item = await options()
    expect(item('Group by team').getAttribute('aria-checked')).toBe('true')
    expect(item('Show profile').getAttribute('aria-checked')).toBe('false')
    expect(item('Show runtime').getAttribute('aria-checked')).toBe('false')
    const docs = await row('docs-bot')
    expect(docs.textContent).not.toContain('claude')
    expect(within(docs).queryByTestId('runtime-mark')).toBeNull()
  })

  it('show the profile under each name when asked, remember it, and keep the menu open', async () => {
    const bots = [makeBot('worker', 'idle', 'ready', { profile: 'claude-work' }), makeBot('sandboxed', 'idle', 'ready', { profile: 'claude-work', runtime: 'docker', sandboxed: true })]
    const view = open(bots)
    const item = await options()
    fireEvent.click(item('Show profile'))
    // Only the profile: its name, and nothing of the runtime.
    await waitFor(async () => expect((await row('worker')).textContent).toContain('claude-work'))
    expect(localStorage.getItem('zuis-bots-show-profile')).toBe('1')
    expect((await row('worker')).textContent).not.toContain('local')
    expect((await row('worker')).textContent).not.toContain('Claude Code')
    // The menu stays, so a second switch can be flipped.
    fireEvent.click(item('Show runtime'))
    await waitFor(async () => expect(within(await row('sandboxed')).getByTestId('runtime-mark').textContent).toBe('docker'))
    expect(localStorage.getItem('zuis-bots-show-runtime')).toBe('1')
    expect((await row('sandboxed')).textContent).toMatch(/claude-work\s*·\s*docker/)
    expect(screen.queryByRole('menu', { name: 'List options' })).not.toBeNull()
    view.unmount()
    // Another visit: the choice is still there.
    open(bots)
    expect((await row('worker')).textContent).toContain('claude-work')
    expect(within(await row('sandboxed')).getByTestId('runtime-mark').getAttribute('title')).toBe('docker · sandboxed')
  })

  it('show only the runtime when only that is on', async () => {
    open([makeBot('worker', 'idle', 'ready', { profile: 'claude-work' })])
    const item = await options()
    fireEvent.click(item('Show runtime'))
    await waitFor(async () => expect(within(await row('worker')).getByTestId('runtime-mark').textContent).toBe('local'))
    expect((await row('worker')).textContent).not.toContain('claude-work')
  })

  it('keep the old key for the grouping, and an ungrouped list', async () => {
    open()
    const item = await options()
    fireEvent.click(item('Group by team'))
    await waitFor(() => expect(localStorage.getItem('zuis-bots-group-by-team')).toBe('0'))
    expect(screen.queryByRole('button', { name: /^Release/ })).toBeNull()
  })

  it('leave nothing out of the tooltip when the lines are hidden', async () => {
    open()
    expect((await row('sandbox-bot')).title).toBe('idle · ready · Claude Code · docker · sandboxed')
  })
})

describe('a bot that is gone, in the list', () => {
  it('shows the word gone in place of a dot, and says so to a screen reader', async () => {
    open()
    const lost = await row('lost-bot')
    expect(lost.querySelector('.status-tag')?.textContent).toBe('gone')
    expect(lost.querySelector('.status-dot')).toBeNull()
    expect(lost.querySelector('.sr-only')?.textContent).toBe('stopped, gone')
    expect(lost.title).toBe('stopped · gone · Claude Code · docker · sandboxed')
  })
})
