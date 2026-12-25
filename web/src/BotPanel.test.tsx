import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { createApi } from '@/api/client'
import { ApiContext } from '@/api/context'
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

// The panel group saves its sizes a moment after they change. A save that
// is still waiting when the next test starts lands after its localStorage.clear()
// and opens that test with the panel already hidden (its menu then says
// "Show bot panel"). So each test ends by unmounting, letting that save happen
// (timers fire in order, so a later one is enough), and only then clearing.
afterEach(async () => {
  cleanup()
  await new Promise((ok) => setTimeout(ok, 300))
  localStorage.clear()
})

async function open() {
  const view = render(
    <ApiContext.Provider value={createApi(createMock({ delay: 0 }).fetch, 'http://zuis.test')}>
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/bots/docs-bot']}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  await screen.findByLabelText('Message')
  return view
}

const size = () => Number(document.querySelector<HTMLElement>('[data-panel-id="bots-list"]')!.dataset.panelSize)
const show = () => screen.queryByRole('button', { name: 'Show bot panel' })

async function menu() {
  fireEvent.keyDown(screen.getByRole('button', { name: 'Bot menu' }), { key: 'Enter' })
  await screen.findByRole('menuitem', { name: 'Details' })
  return (name: string) => screen.queryByRole('menuitem', { name })
}

describe('the bot panel', () => {
  it('is hidden from the bot menu and shown again by the button at the edge', async () => {
    await open()
    expect(show()).toBeNull()
    fireEvent.click((await menu())('Hide bot panel')!)
    await waitFor(() => expect(size()).toBe(0))
    fireEvent.click(show()!)
    await waitFor(() => expect(size()).toBeGreaterThan(0))
    expect(show()).toBeNull()
  })

  it('is shown again from the bot menu', async () => {
    await open()
    fireEvent.click((await menu())('Hide bot panel')!)
    await waitFor(() => expect(show()).toBeTruthy())
    const item = await menu()
    expect(item('Hide bot panel')).toBeNull()
    fireEvent.click(item('Show bot panel')!)
    await waitFor(() => expect(size()).toBeGreaterThan(0))
  })

  it('collapses when its edge is moved past its smallest width', async () => {
    await open()
    const handle = screen.getByRole('separator', { name: 'Resize the bot list' })
    for (let i = 0; i < 3 && !show(); i++) fireEvent.keyDown(handle, { key: 'ArrowLeft' })
    await waitFor(() => expect(size()).toBe(0))
    expect(show()).toBeTruthy()
  })

  it('stays hidden when the page is opened again', async () => {
    const first = await open()
    fireEvent.click((await menu())('Hide bot panel')!)
    await waitFor(() => expect(show()).toBeTruthy())
    // The sizes are saved a moment later.
    await new Promise((ok) => setTimeout(ok, 300))
    first.unmount()
    await open()
    await waitFor(() => expect(show()).toBeTruthy())
    expect(size()).toBe(0)
  })

  it('is not offered on a phone', async () => {
    wide = false
    await open()
    expect((await menu())('Hide bot panel')).toBeNull()
    expect(show()).toBeNull()
  })
})

describe('above the composer', () => {
  it.each(['transcript', 'terminal'])('there is no line, in the %s', async (view) => {
    await open()
    fireEvent.click(screen.getByRole('button', { name: view }))
    const dock = screen.getByTestId('composer-dock')
    expect(dock.contains(screen.getByLabelText('Message'))).toBe(true)
    expect(dock.className).not.toMatch(/\bborder/)
  })
})
