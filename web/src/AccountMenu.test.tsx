import { QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import pkg from '../package.json'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createQueries } from '@/api/session'
import { createMock, type MockAuth } from '@/mock/server'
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

const PASSWORD = 'a long enough password'

async function menu(auth?: MockAuth) {
  const mock = createMock({ delay: 0, auth })
  const client = createQueries()
  client.setDefaultOptions({ queries: { retry: false } })
  render(
    <ApiContext.Provider value={createApi(mock.fetch, 'http://zuis.test', EVERYTHING)}>
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/bots']}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  const button = await screen.findByRole('button', { name: /Account menu/ })
  // Sign-in has settled by the time the button is there; the session is read.
  await screen.findAllByText('docs-bot')
  fireEvent.keyDown(button, { key: 'Enter' })
  return { mock, button, list: await screen.findByRole('menu') }
}
const items = (list: HTMLElement) => within(list).getAllByRole('menuitem').map((i) => (i.getAttribute('aria-label') ? 'Theme' : i.textContent?.trim()))

describe('the account menu', () => {
  it('of a single sign-on session names the sub, and lists Logs, Profiles, Password, Theme, Sign out', async () => {
    const { button, list } = await menu({ password: PASSWORD, oidc: true, sub: 'user-7f3a9c2e-0b1d-4e55-9a31-5c0d2a7e8b64', signedIn: true })
    expect(list.querySelector('b')?.textContent).toBe('user-7f3a9c2e-0b1d-4e55-9a31-5c0d2a7e8b64')
    expect(items(list)).toEqual(['Logs', 'Profiles', 'Password', 'Theme', 'Sign out'])
    // The bar holds the name too, to be cut by its width.
    expect(button.textContent).toContain('user-7f3a9c2e')
    expect(list.textContent).not.toMatch(/Signed in/i)
  })

  it('of a password session has no header and no name', async () => {
    const { button, list } = await menu({ password: PASSWORD, signedIn: true })
    expect(items(list)).toEqual(['Logs', 'Profiles', 'Password', 'Theme', 'Sign out'])
    // The first thing in the menu is Logs.
    expect(within(list).getAllByRole('menuitem')[0]).toBe(list.firstElementChild)
    expect(list.textContent).not.toMatch(/Signed in/i)
    expect(button.textContent).toBe('')
  })

  it('with auth off has no header, no Password and no Sign out', async () => {
    const { list } = await menu()
    expect(items(list)).toEqual(['Logs', 'Profiles', 'Theme'])
    expect(list.textContent).not.toMatch(/Signed in|Auth is off/i)
  })

  it('ends with the versions of the page and of zuisd, and the logo has none', async () => {
    const { list } = await menu()
    expect(list.lastElementChild?.textContent).toBe(`zuis ${pkg.version} · zuisd 0.2.0`)
    expect(screen.getByRole('banner', { hidden: true }).textContent).not.toContain(pkg.version)
  })

  it('takes to the logs and to the profiles', async () => {
    const { list } = await menu()
    expect(within(list).getByRole('menuitem', { name: 'Logs' }).getAttribute('href')).toBe('/logs')
    expect(within(list).getByRole('menuitem', { name: 'Profiles' }).getAttribute('href')).toBe('/profiles')
    cleanup()
  })

  it('changes the theme and stays open', async () => {
    const { list } = await menu()
    const before = document.documentElement.classList.contains('dark')
    fireEvent.click(within(list).getByRole('menuitem', { name: /^Theme/ }))
    expect(document.documentElement.classList.contains('dark')).toBe(!before)
    expect(screen.getByRole('menu')).toBeTruthy()
  })
})
