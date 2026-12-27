import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import { createApi, ZUISD } from '@/api/client'
import { ApiContext } from '@/api/context'
import type { TeamsDoc } from '@/api/types'
import { createMock } from '@/mock/server'
import { App } from './App'

let wide = true
const widthChanged = new Set<() => void>()
beforeEach(() => {
  wide = true
  window.matchMedia = (query: string) =>
    ({
      get matches() {
        return wide && query.includes('768')
      },
      media: query,
      addEventListener: (_: string, changed: () => void) => widthChanged.add(changed),
      removeEventListener: (_: string, changed: () => void) => widthChanged.delete(changed),
    }) as unknown as MediaQueryList
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
})

const get = async (mock: ReturnType<typeof createMock>) =>
  (await (await mock.fetch(new Request('http://zuis.test/v1/teams'))).json()) as TeamsDoc
const put = (mock: ReturnType<typeof createMock>, doc: TeamsDoc) =>
  mock.fetch(new Request('http://zuis.test/v1/teams', { method: 'PUT', body: JSON.stringify(doc) }))

/** The dialog, open over one team with `docs-bot` in it and one empty team. */
async function manage(path = '/bots') {
  const mock = createMock({ delay: 0 })
  const rev = (await get(mock)).rev
  await put(mock, {
    version: 1,
    rev,
    teams: [
      { id: 'a', name: 'Docs', members: ['docs-bot'] },
      { id: 'b', name: 'Release', members: [] },
    ],
  })
  const sent: TeamsDoc[] = []
  const fetch = async (request: Request) => {
    if (request.method === 'PUT') sent.push((await request.clone().json()) as TeamsDoc)
    return mock.fetch(request)
  }
  render(
    <ApiContext.Provider value={createApi(fetch, 'http://zuis.test', ZUISD)}>
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter initialEntries={[path]}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  await screen.findByRole('button', { name: /^Docs/ })
  fireEvent.keyDown(screen.getByRole('button', { name: 'List options' }), { key: 'Enter' })
  fireEvent.click(await screen.findByRole('menuitem', { name: 'Manage teams…' }))
  const dialog = within(await screen.findByRole('alertdialog', { name: /Manage teams/ }))
  const save = () => dialog.getByRole('button', { name: 'Save' }) as HTMLButtonElement
  const team = (name: string) => fireEvent.click(dialog.getByRole('button', { name: new RegExp(`^${name}`) }))
  return { mock, sent, dialog, save, team }
}

const names = (doc: TeamsDoc) => doc.teams.map((t) => [t.name, t.members])

describe('managing teams', () => {
  it('moves a bot by ticking it, and saves once with the rev it read', async () => {
    const t = await manage()
    expect(t.save().disabled).toBe(true)
    const rev = (await get(t.mock)).rev
    t.team('Release')
    fireEvent.click(t.dialog.getByRole('checkbox', { name: 'docs-bot in Release' }))
    expect(t.dialog.getByText('from Docs')).toBeTruthy()
    expect(t.dialog.getByText('1 change')).toBeTruthy()
    fireEvent.click(t.save())
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(t.sent).toHaveLength(1)
    expect(t.sent[0].rev).toBe(rev)
    expect(names(await get(t.mock))).toEqual([['Docs', []], ['Release', ['docs-bot']]])
    // The list shows it at once.
    expect((await screen.findByRole('button', { name: /^Release/ })).textContent).toContain('1')
  })

  it('adds a team with a name nothing else has', async () => {
    const t = await manage()
    fireEvent.click(t.dialog.getByRole('button', { name: '+ New team' }))
    expect(t.dialog.getByText('Enter a team name.')).toBeTruthy()
    fireEvent.change(t.dialog.getByLabelText('Team name'), { target: { value: ' docs ' } })
    expect(t.dialog.getByText('A team named “docs” already exists.')).toBeTruthy()
    expect(t.save().disabled).toBe(true)
    fireEvent.change(t.dialog.getByLabelText('Team name'), { target: { value: ' Review ' } })
    fireEvent.click(t.save())
    await waitFor(async () => expect(names(await get(t.mock)).at(-1)).toEqual(['Review', []]))
  })

  it('asks before it deletes a team', async () => {
    const t = await manage()
    fireEvent.click(t.dialog.getByRole('button', { name: 'Delete team…' }))
    expect(screen.getByText(/Its 1 bot stays/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Delete team' }))
    fireEvent.click(t.save())
    await waitFor(async () => expect(names(await get(t.mock))).toEqual([['Release', []]]))
  })

  it('loads the newer teams when it was saving over them, and says so', async () => {
    const t = await manage()
    const now = await get(t.mock)
    await put(t.mock, { ...now, teams: [...now.teams, { id: 'c', name: 'Elsewhere', members: [] }] })
    t.team('Release')
    fireEvent.click(t.dialog.getByRole('checkbox', { name: 'docs-bot in Release' }))
    fireEvent.click(t.save())
    expect((await screen.findByRole('alert')).textContent).toContain('Someone changed the teams')
    expect(await t.dialog.findByRole('button', { name: /^Elsewhere/ })).toBeTruthy()
    expect(t.dialog.getByText('No changes')).toBeTruthy()
    expect(names(await get(t.mock))[0]).toEqual(['Docs', ['docs-bot']])
  })

  it('stays, with its changes, when a bot page gets narrow', async () => {
    const t = await manage('/bots/helper')
    t.team('Release')
    fireEvent.click(t.dialog.getByRole('checkbox', { name: 'docs-bot in Release' }))
    act(() => {
      wide = false
      widthChanged.forEach((changed) => changed())
    })
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    expect(t.dialog.getByText('1 change')).toBeTruthy()
  })

  it('is two screens on a phone', async () => {
    wide = false
    const t = await manage()
    expect(t.dialog.queryByRole('checkbox')).toBeNull()
    t.team('Docs')
    expect(t.dialog.getByRole('checkbox', { name: 'docs-bot in Docs' })).toBeTruthy()
    fireEvent.click(t.dialog.getByRole('button', { name: 'Back' }))
    expect(t.dialog.getByRole('button', { name: /^Release/ })).toBeTruthy()
  })
})

describe('the mock, as zuisd', () => {
  it('raises rev only when the removed bot was in a team', async () => {
    const mock = createMock({ delay: 0 })
    await put(mock, { version: 1, rev: (await get(mock)).rev, teams: [{ id: 'a', name: 'Docs', members: ['docs-bot'] }] })
    const before = (await get(mock)).rev
    const remove = (name: string) => mock.fetch(new Request(`http://zuis.test/v1/bots/${name}?force=true`, { method: 'DELETE' }))
    await remove('helper')
    expect((await get(mock)).rev).toBe(before)
    await remove('docs-bot')
    expect(await get(mock)).toMatchObject({ rev: before + 1, teams: [{ members: [] }] })
  })
})
