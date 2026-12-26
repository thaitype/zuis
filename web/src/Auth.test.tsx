import { QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createQueries, SESSION_KEY } from '@/api/session'
import { createMock, type MockAuth } from '@/mock/server'
import { passwordProblem } from '@/lib/password'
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

function open(auth?: MockAuth, path = '/bots') {
  const mock = createMock({ delay: 0, auth })
  const client = createQueries()
  client.setDefaultOptions({ queries: { retry: false } })
  render(
    <ApiContext.Provider value={createApi(mock.fetch, 'http://zuis.test', EVERYTHING)}>
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[path]}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  return { mock, client }
}

const type = async (label: string | RegExp, value: string) =>
  fireEvent.change(await screen.findByLabelText(label), { target: { value } })

describe('the password rules of the setup page', () => {
  it('counts characters at the bottom, bytes at the top, and wants the two to match', () => {
    expect(passwordProblem('eleven char', 'eleven char')).toMatch(/at least 12/)
    expect(passwordProblem('twelve chars', 'twelve chars')).toBeUndefined()
    expect(passwordProblem('é'.repeat(12), 'é'.repeat(12))).toBeUndefined()
    expect(passwordProblem('a'.repeat(1025), 'a'.repeat(1025))).toMatch(/at most 1024/)
    expect(passwordProblem('é'.repeat(513), 'é'.repeat(513))).toMatch(/at most 1024/)
    expect(passwordProblem('twelve chars', 'twelve charz')).toMatch(/differ/)
  })
})

describe('signing in', () => {
  it('shows no login and no sign-out while auth is off', async () => {
    open(undefined, '/bots')
    expect((await screen.findAllByText('docs-bot')).length).toBeGreaterThan(0)
    fireEvent.keyDown(screen.getByRole('button', { name: /Account menu/ }), { key: 'Enter' })
    expect(await screen.findByRole('menuitem', { name: 'Logs' })).toBeTruthy()
    expect(screen.queryByRole('menuitem', { name: 'Sign out' })).toBeNull()
    expect(screen.queryByRole('heading', { name: 'Sign in' })).toBeNull()
  })

  it('asks for the setup code while no password is set, and signs in with it', async () => {
    const { mock } = open({ code: 'ABCD2345' })
    expect(await screen.findByRole('heading', { name: 'Set a password' })).toBeTruthy()
    // Nothing of the app was asked for.
    expect(mock.calls.filter((c) => c.includes('/bots'))).toEqual([])

    await type('Setup code', 'WRONG000')
    await type('Password', PASSWORD)
    await type('Password again', PASSWORD)
    fireEvent.click(screen.getByRole('button', { name: 'Set the password and sign in' }))
    expect((await screen.findByRole('alert')).textContent).toMatch(/not the setup code/)

    // A short or different password is told before zuisd is asked.
    await type('Password', 'short')
    expect(screen.getByRole('alert').textContent).toMatch(/at least 12/)
    const asked = mock.calls.length
    fireEvent.submit(screen.getByRole('button', { name: 'Set the password and sign in' }).closest('form')!)
    expect(mock.calls.length).toBe(asked)

    await type('Setup code', 'ABCD2345')
    await type('Password', PASSWORD)
    fireEvent.click(screen.getByRole('button', { name: 'Set the password and sign in' }))
    expect((await screen.findAllByText('docs-bot')).length).toBeGreaterThan(0)
  })

  it('shows the login once a password is set, and refuses a wrong one', async () => {
    open({ password: PASSWORD })
    expect(await screen.findByRole('heading', { name: 'Sign in' })).toBeTruthy()
    await type('Password', 'not the password at all')
    fireEvent.click(screen.getByRole('button', { name: 'Sign in' }))
    expect((await screen.findByRole('alert')).textContent).toMatch(/password is wrong/)
    expect(screen.queryAllByText('docs-bot')).toEqual([])

    await type('Password', PASSWORD)
    fireEvent.click(screen.getByRole('button', { name: 'Sign in' }))
    expect((await screen.findAllByText('docs-bot')).length).toBeGreaterThan(0)
  })

  it('sends the CSRF value with a write', async () => {
    const { mock } = open({ password: PASSWORD }, '/bots/docs-bot')
    await type('Password', PASSWORD)
    fireEvent.click(await screen.findByRole('button', { name: 'Sign in' }))
    const box = await screen.findByLabelText('Message')
    fireEvent.change(box, { target: { value: 'run the tests' } })
    fireEvent.keyDown(box, { key: 'Enter' })
    // The mock answers 403 csrf_failed to a write that does not carry it.
    await waitFor(() => expect((box as HTMLTextAreaElement).value).toBe(''))
    expect(mock.calls).toContain('POST /v1/bots/docs-bot/messages')
  })

  it('goes back to the login when the session ends, and again to the app after it', async () => {
    const { mock, client } = open({ password: PASSWORD })
    await type('Password', PASSWORD)
    fireEvent.click(await screen.findByRole('button', { name: 'Sign in' }))
    expect((await screen.findAllByText('docs-bot')).length).toBeGreaterThan(0)

    mock.expire()
    // The next read, such as the poll of the list, is answered with 401.
    await client.invalidateQueries({ queryKey: ['bots'] })
    expect(await screen.findByRole('heading', { name: 'Sign in' })).toBeTruthy()
    expect(screen.queryAllByText('docs-bot')).toEqual([])

    await type('Password', PASSWORD)
    fireEvent.click(screen.getByRole('button', { name: 'Sign in' }))
    expect((await screen.findAllByText('docs-bot')).length).toBeGreaterThan(0)
  })

  it('signs out from the top bar', async () => {
    const { mock } = open({ password: PASSWORD })
    await type('Password', PASSWORD)
    fireEvent.click(await screen.findByRole('button', { name: 'Sign in' }))
    fireEvent.keyDown(await screen.findByRole('button', { name: /Account menu/ }), { key: 'Enter' })
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Sign out' }))
    expect(await screen.findByRole('heading', { name: 'Sign in' })).toBeTruthy()
    expect(mock.calls).toContain('POST /v1/auth/logout')
    cleanup()
  })

  it('offers the single sign-on beside the password when it is on, and back to this page', async () => {
    open({ password: PASSWORD, oidc: true }, '/bots/docs-bot?tab=terminal')
    const link = await screen.findByRole('link', { name: 'Sign in with SSO' })
    // Only a path of this site is asked to come back to.
    expect(link.getAttribute('href')).toBe('/v1/auth/oidc/start?return=%2Fbots%2Fdocs-bot%3Ftab%3Dterminal')
    expect(screen.getByLabelText('Password')).toBeTruthy()
  })

  it('offers only the single sign-on when the password is off', async () => {
    open({ oidc: true, local: false })
    expect(await screen.findByRole('link', { name: 'Sign in with SSO' })).toBeTruthy()
    expect(screen.queryByLabelText('Password')).toBeNull()
  })

  it('offers only the single sign-on while no password is set, and the setup form behind a link', async () => {
    open({ oidc: true, code: 'ABCD2345' }, '/bots/docs-bot')
    const link = await screen.findByRole('link', { name: 'Sign in with SSO' })
    expect(link.getAttribute('href')).toBe('/v1/auth/oidc/start?return=%2Fbots%2Fdocs-bot')
    // The form is not there until it is asked for.
    expect(screen.queryByLabelText('Setup code')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Set a password instead' }))
    expect(await screen.findByLabelText('Setup code')).toBeTruthy()
    expect(screen.getByRole('heading', { name: 'Set a password' })).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Set a password instead' })).toBeNull()
    expect(screen.getByRole('link', { name: 'Sign in with SSO' })).toBeTruthy()
  })

  it('shows no single sign-on on the setup page when it is off', async () => {
    open({ code: 'ABCD2345' })
    await screen.findByRole('heading', { name: 'Set a password' })
    expect(screen.getByLabelText('Setup code')).toBeTruthy()
    expect(screen.queryByRole('link', { name: 'Sign in with SSO' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Set a password instead' })).toBeNull()
  })

  it('shows no single sign-on button when it is off', async () => {
    open({ password: PASSWORD })
    await screen.findByLabelText('Password')
    expect(screen.queryByRole('link', { name: 'Sign in with SSO' })).toBeNull()
  })

  it('sets the first password in Settings, with no current password, for a browser signed in by the provider', async () => {
    const { mock } = open({ oidc: true, signedIn: true }, '/settings')
    expect(await screen.findByRole('heading', { name: 'Set a password' })).toBeTruthy()
    expect(screen.queryByLabelText('Current password')).toBeNull()
    await type('New password', 'a first password, long enough')
    await type('New password again', 'a first password, long enough')
    fireEvent.click(screen.getByRole('button', { name: 'Set a password' }))
    expect(await screen.findByRole('status')).toBeTruthy()
    expect(mock.calls).toContain('POST /v1/auth/password')
    // Now there is one: the change form asks for the current one.
    expect(await screen.findByLabelText('Current password')).toBeTruthy()
    expect(screen.getByRole('heading', { name: 'Change the password' })).toBeTruthy()
  })

  it('wants the current password to change one, and says when it is wrong', async () => {
    open({ password: PASSWORD, oidc: true, signedIn: true }, '/settings')
    expect(await screen.findByRole('heading', { name: 'Change the password' })).toBeTruthy()
    await type('New password', 'another password, long enough')
    await type('New password again', 'another password, long enough')
    expect((screen.getByRole('button', { name: 'Change the password' }) as HTMLButtonElement).disabled).toBe(true)
    await type('Current password', 'not the one at all')
    fireEvent.click(screen.getByRole('button', { name: 'Change the password' }))
    expect((await screen.findByRole('alert')).textContent).toMatch(/current password is wrong/)
    await type('Current password', PASSWORD)
    fireEvent.click(screen.getByRole('button', { name: 'Change the password' }))
    expect((await screen.findByRole('status')).textContent).toMatch(/changed/)
  })

  it('shows the way to Settings only for a session of a browser', async () => {
    open({ password: PASSWORD, signedIn: true })
    fireEvent.keyDown(await screen.findByRole('button', { name: /Account menu/ }), { key: 'Enter' })
    expect(await screen.findByRole('menuitem', { name: 'Password' })).toBeTruthy()
    cleanup()
    open(undefined, '/bots')
    await screen.findAllByText('docs-bot')
    fireEvent.keyDown(screen.getByRole('button', { name: /Account menu/ }), { key: 'Enter' })
    await screen.findByRole('menuitem', { name: 'Logs' })
    expect(screen.queryByRole('menuitem', { name: 'Password' })).toBeNull()
  })

  it('keeps the session in memory only', () => {
    expect(SESSION_KEY).toEqual(['session'])
    expect(localStorage.length).toBe(0)
  })
})
