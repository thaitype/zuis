// The Settings page: one case for each rule of it (@ref CORE-16).
import { QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { useEffect } from 'react'
import { MemoryRouter, useLocation } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import { createApi, EVERYTHING } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createQueries } from '@/api/session'
import type { ProfileInfo } from '@/api/types'
import { makeBot, profiles as fixtureProfiles } from '@/mock/fixtures'
import { createMock, type MockOptions } from '@/mock/server'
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
const COMMAND = 'TOKEN=zz-secret claude'

const STORED: ProfileInfo = {
  name: 'work',
  kind: 'claude-code',
  description: 'Work account',
  model: 'sonnet',
  permission_mode: 'plan',
  while_working: 'steer',
  source: 'stored',
}
const CONFIG: ProfileInfo = { name: 'night', kind: 'claude-code', permission_mode: 'manual', while_working: 'queue', source: 'config' }
const PROFILES = () => [...fixtureProfiles().filter((p) => p.source === 'builtin'), { ...STORED }, CONFIG]
const BOTS = () => [
  makeBot('reviewer', 'idle', 'ready', { profile: 'work' }),
  makeBot('docs', 'stopped', 'stopped', { profile: 'work' }),
  makeBot('nightly', 'working', 'working', { profile: 'night' }),
]

let at = '/'
function Where() {
  const { pathname } = useLocation()
  useEffect(() => {
    at = pathname
  }, [pathname])
  return null
}

interface Open extends MockOptions {
  path?: string
  /** Answers in place of the mock; `undefined` leaves the request to it. */
  instead?: (request: Request) => Response | undefined
}

function open({ path = '/settings', instead, ...options }: Open = {}) {
  const mock = createMock({ delay: 0, profiles: PROFILES(), bots: BOTS(), ...options })
  /** The body of each write, by method and path. */
  const sent: [string, Record<string, unknown>][] = []
  const fetch = async (request: Request) => {
    const url = new URL(request.url)
    if (request.method === 'PUT' || request.method === 'POST') {
      const text = await request.clone().text()
      sent.push([`${request.method} ${url.pathname}`, text ? JSON.parse(text) : {}])
    }
    return instead?.(request) ?? mock.fetch(request)
  }
  const client = createQueries()
  client.setDefaultOptions({ queries: { retry: false } })
  render(
    <ApiContext.Provider value={createApi(fetch, 'http://zuis.test', EVERYTHING)}>
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[path]}>
          <App />
          <Where />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  return { mock, sent, client }
}

const refused = (message: string) =>
  new Response(JSON.stringify({ error: { code: 'internal', message, retry_safe: false } }), {
    status: 500,
    headers: { 'Content-Type': 'application/json' },
  })

const row = async (name: string) => (await screen.findByText(name, { selector: 'li b' })).closest('li')!
const press = (scope: HTMLElement, name: string | RegExp) => fireEvent.click(within(scope).getByRole('button', { name }))
const dialog = () => screen.getByRole('dialog')
const type = (label: string | RegExp, value: string) => fireEvent.change(within(dialog()).getByLabelText(label), { target: { value } })
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())

async function edit(name = 'work') {
  press(await row(name), 'Edit')
  return dialog()
}

async function duplicate(name: string) {
  if (name === 'work') {
    fireEvent.pointerDown(within(await row(name)).getByRole('button', { name: `More for ${name}` }), { button: 0 })
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Duplicate' }))
  } else {
    press(await row(name), 'Duplicate')
  }
  return dialog()
}

describe('the Settings page', () => {
  it('has Bots, Profiles and Sign-in, in this order', async () => {
    open()
    await row('work')
    expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual(['Bots', 'Profiles', 'Sign-in'])
    expect(screen.getByRole('banner').textContent).toContain('/ Settings')
  })

  it('is where the old link to the profiles leads', async () => {
    open({ path: '/profiles' })
    await row('work')
    expect(at).toBe('/settings')
  })

  it('is in the menu for everybody, with auth off too, and Profiles and Password are not', async () => {
    for (const auth of [undefined, { oidc: true, signedIn: true, local: false }, { password: PASSWORD, signedIn: true }]) {
      open({ path: '/bots', auth })
      await screen.findAllByText('reviewer')
      fireEvent.keyDown(screen.getByRole('button', { name: /Account menu/ }), { key: 'Enter' })
      const menu = await screen.findByRole('menu')
      expect(within(menu).getByRole('menuitem', { name: 'Settings' }).getAttribute('href')).toBe('/settings')
      expect(within(menu).queryByRole('menuitem', { name: /Profiles|Password/ })).toBeNull()
      cleanup()
    }
  })

  it('says so when there is no password to set, and shows the rest', async () => {
    open()
    await row('work')
    expect(await screen.findByText('This sign-in has no password to set.')).toBeTruthy()
    expect(screen.queryByRole('button', { name: /password/i })).toBeNull()
    expect(screen.getByRole('switch', { name: 'Auto trust' })).toBeTruthy()
  })
})

describe('auto trust', () => {
  const trust = () => screen.getByRole('switch', { name: 'Auto trust' }) as HTMLButtonElement
  const ready = () => waitFor(() => expect(trust().disabled).toBe(false))

  it('turns on and says how many running bots use it later', async () => {
    const { sent } = open()
    await ready()
    expect(trust().getAttribute('aria-checked')).toBe('false')
    expect(screen.queryByRole('status')).toBeNull()
    fireEvent.click(trust())
    expect((await screen.findByRole('status')).textContent).toBe(' On. The 2 bots that run now use it after their next start.')
    expect(trust().getAttribute('aria-checked')).toBe('true')
    expect(sent).toContainEqual(['PUT /v1/settings', { auto_trust: true }])
    await ready()
    fireEvent.click(trust())
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('Off. The next new folder asks again. Folders that are trusted stay trusted.'))
    expect(trust().getAttribute('aria-checked')).toBe('false')
  })

  it('gives no number when the bot list is not there', async () => {
    open({ instead: (r) => (r.method === 'GET' && r.url.includes('/v1/bots') ? refused('no list') : undefined) })
    await ready()
    fireEvent.click(trust())
    expect((await screen.findByRole('status')).textContent).toContain('On. The bots that run now use it after their next start.')
  })

  it('stays as zuisd has it when the write fails, and shows why', async () => {
    open({ instead: (r) => (r.method === 'PUT' ? refused('cannot write the state') : undefined) })
    await ready()
    fireEvent.click(trust())
    expect((await screen.findByRole('alert')).textContent).toBe('cannot write the state')
    expect(trust().getAttribute('aria-checked')).toBe('false')
    expect(screen.queryByRole('status')).toBeNull()
  })
})

describe('the profiles', () => {
  it('have Edit when stored, View when not, and Duplicate all', async () => {
    open()
    const stored = await row('work')
    expect(within(stored).getByRole('button', { name: 'Edit' })).toBeTruthy()
    expect(within(stored).queryByRole('button', { name: 'View' })).toBeNull()
    expect(stored.textContent).toContain('Work account · While the bot works: Steer')
    for (const name of ['claude', 'night']) {
      const fixed = await row(name)
      expect(within(fixed).queryByRole('button', { name: 'Edit' })).toBeNull()
      expect(within(fixed).getByRole('button', { name: 'View' })).toBeTruthy()
      expect(within(fixed).getByRole('button', { name: 'Duplicate' })).toBeTruthy()
    }
  })

  it('from config.toml say where that file is', async () => {
    open()
    press(await row('night'), 'View')
    const text = dialog().textContent
    expect(text).toContain('This profile is in config.toml in zuisd’s config folder (node/config under ZUIS_HOME, ~/.zuis by default).')
    expect(text).toContain('Botsnightly')
    press(dialog(), 'Duplicate')
    expect(screen.getByRole('dialog', { name: 'Duplicate night' })).toBeTruthy()
  })
})

describe('editing a profile', () => {
  it('shows name and agent fixed, the bots that use it, and no command', async () => {
    open()
    const form = await edit()
    expect(within(form).queryByLabelText('Name')).toBeNull()
    expect(within(form).queryByLabelText('Agent')).toBeNull()
    expect(form.textContent).toContain('2 bots use this profile: docs, reviewer. A change applies from the next start of each.')
    expect(form.textContent).toContain('Kept as it is. zuis does not show it, since it may hold a key.')
    expect(within(form).queryByLabelText('Command')).toBeNull()
  })

  it('sends the permission mode as it was read, and no command', async () => {
    const { sent } = open()
    const form = await edit()
    expect(form.textContent).toContain('Permission mode: plan')
    type('Model (optional)', 'opus')
    press(form, 'Save profile')
    await closed()
    expect(sent).toContainEqual([
      'PUT /v1/profiles/work',
      { kind: 'claude-code', description: 'Work account', model: 'opus', permission_mode: 'plan', while_working: 'steer' },
    ])
  })

  it('leaves an emptied field out, never as ""', async () => {
    const { sent } = open()
    const form = await edit()
    type('Description (optional)', '')
    type('Model (optional)', '  ')
    press(form, 'Save profile')
    await closed()
    expect(sent.at(-1)![1]).toEqual({ kind: 'claude-code', permission_mode: 'plan', while_working: 'steer' })
  })

  it('leaves the command out when Replace is opened and left empty', async () => {
    const { sent } = open()
    for (const typed of ['', '   ']) {
      const form = await edit()
      press(form, 'Replace…')
      expect(form.textContent).toContain('Left empty, the old command stays.')
      type('Command', typed)
      press(form, 'Save profile')
      await closed()
      expect(sent.at(-1)![1]).not.toHaveProperty('command')
    }
  })

  it('goes back to the kept command and drops what was typed', async () => {
    const { sent } = open()
    const form = await edit()
    press(form, 'Replace…')
    type('Command', COMMAND)
    press(form, 'Keep the old one')
    expect(form.textContent).toContain('Kept as it is.')
    press(form, 'Replace…')
    expect((within(form).getByLabelText('Command') as HTMLInputElement).value).toBe('')
    press(form, 'Keep the old one')
    press(form, 'Save profile')
    await closed()
    expect(sent.at(-1)![1]).not.toHaveProperty('command')
  })

  it('sends a typed command, and afterwards says who uses the profile and from when', async () => {
    const { sent } = open()
    const form = await edit()
    press(form, 'Replace…')
    type('Command', COMMAND)
    press(form, 'Save profile')
    await closed()
    expect(sent.at(-1)![1]).toHaveProperty('command', COMMAND)
    expect(screen.getByRole('status').textContent).toContain(
      'Saved work. docs, reviewer use it from their next start. Until then they keep what they started with.',
    )
  })

  it('keeps what was typed when zuisd refuses, and shows why', async () => {
    open({ instead: (r) => (r.method === 'PUT' ? refused('no such flag') : undefined) })
    const form = await edit()
    press(form, 'Replace…')
    type('Command', COMMAND)
    type('Description (optional)', 'typed')
    press(form, 'Save profile')
    expect((await within(form).findByRole('alert')).textContent).toBe('no such flag')
    expect((within(form).getByLabelText('Command') as HTMLInputElement).value).toBe(COMMAND)
    expect((within(form).getByLabelText('Description (optional)') as HTMLInputElement).value).toBe('typed')
  })

  it('holds a typed command nowhere once the form is closed', async () => {
    for (const fails of [false, true]) {
      const { client } = open({ instead: (r) => (fails && r.method === 'PUT' ? refused('no') : undefined) })
      const form = await edit()
      press(form, 'Replace…')
      type('Command', COMMAND)
      press(form, 'Save profile')
      if (fails) {
        await within(form).findByRole('alert')
        press(form, 'Cancel')
      }
      await closed()
      const held = () =>
        JSON.stringify([
          client.getMutationCache().getAll().map((m) => m.state.variables),
          client.getQueryCache().getAll().map((q) => [q.queryKey, q.state.data]),
        ])
      await waitFor(() => expect(held()).not.toContain('zz-secret'))
      expect(JSON.stringify([{ ...localStorage }, { ...sessionStorage }, at, window.location.href])).not.toContain('zz-secret')
      expect(document.body.innerHTML).not.toContain('zz-secret')
      cleanup()
    }
  })

  it('warns that Grok cannot be steered', async () => {
    open({ profiles: [{ ...STORED, kind: 'grok' }] })
    const form = await edit()
    expect(within(form).getByRole('note').textContent).toContain('Grok cannot be steered with its usual settings, so zuis will queue instead.')
    fireEvent.click(within(form).getByRole('radio', { name: /^Queued/ }))
    expect(within(form).queryByRole('note')).toBeNull()
  })
})

describe('duplicating a profile', () => {
  it('copies the command, and takes over the permission mode', async () => {
    const { sent } = open()
    const form = await duplicate('work')
    expect(form.textContent).toContain('Copied from work. zuis does not show it.')
    expect(form.textContent).toContain('Permission mode: plan')
    press(form, 'Create profile')
    await closed()
    expect(sent.at(-1)).toEqual([
      'POST /v1/profiles',
      {
        name: 'work-copy',
        kind: 'claude-code',
        copy_command_from: 'work',
        description: 'Work account',
        model: 'sonnet',
        permission_mode: 'plan',
        while_working: 'steer',
      },
    ])
    expect(await row('work-copy')).toBeTruthy()
  })

  it('with another agent wants a command and takes over neither mode nor model', async () => {
    const { sent } = open()
    const form = await duplicate('work')
    fireEvent.change(within(form).getByLabelText('Agent'), { target: { value: 'grok' } })
    const command = within(form).getByLabelText('Command') as HTMLInputElement
    expect(command.required).toBe(true)
    expect(form.textContent).not.toContain('Permission mode')
    type('Command', 'grok --minimal')
    press(form, 'Create profile')
    await closed()
    expect(sent.at(-1)![1]).toEqual({
      name: 'work-copy',
      kind: 'grok',
      command: 'grok --minimal',
      description: 'Work account',
      while_working: 'steer',
    })
  })

  it('with another agent copies nothing, even for a command of spaces', async () => {
    const { sent } = open()
    const form = await duplicate('work')
    fireEvent.change(within(form).getByLabelText('Agent'), { target: { value: 'grok' } })
    type('Command', '  ')
    press(form, 'Create profile')
    await waitFor(() => expect(sent).toHaveLength(1))
    expect(sent[0][1]).not.toHaveProperty('copy_command_from')
  })

  it('with Replace sends the typed command, and left empty copies', async () => {
    const { sent } = open()
    let form = await duplicate('claude')
    press(form, 'Replace…')
    type('Command', '  ')
    press(form, 'Create profile')
    await closed()
    expect(sent.at(-1)![1]).toHaveProperty('copy_command_from', 'claude')
    expect(sent.at(-1)![1]).not.toHaveProperty('command')
    form = await duplicate('claude')
    type('Name', 'other')
    press(form, 'Replace…')
    type('Command', 'claude --x')
    press(form, 'Create profile')
    await closed()
    expect(sent.at(-1)![1]).toHaveProperty('command', 'claude --x')
    expect(sent.at(-1)![1]).not.toHaveProperty('copy_command_from')
  })
})
