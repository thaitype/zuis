import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it } from 'vitest'
import { createApi } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createMock } from '@/mock/server'
import { App } from './App'

let wide = true
beforeEach(() => {
  wide = true
  window.matchMedia = (query: string) =>
    ({ matches: wide && query.includes('768'), media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
})

async function open() {
  const mock = createMock({ delay: 0 })
  const sent: unknown[] = []
  render(
    <ApiContext.Provider
      value={createApi(async (request: Request) => {
        if (request.url.endsWith('/keys')) sent.push(...(await request.clone().json()).keys)
        return mock.fetch(request)
      }, 'http://zuis.test')}
    >
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/bots/docs-bot']}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  fireEvent.click(await screen.findByRole('button', { name: 'terminal' }))
  const pane = () => screen.queryByRole('group', { name: /click to send keystrokes/ })
  const toggle = () => screen.queryByRole('button', { name: 'Toggle keyboard capture' })
  const settle = () => act(() => new Promise<void>((ok) => setTimeout(ok, 30)))
  return { sent, pane, toggle, settle }
}

describe('keyboard capture', () => {
  it('is on for all bots at first, and armed by focus on the terminal', async () => {
    const t = await open()
    expect(t.toggle()!.textContent).toBe('Keyboard capture: On')
    expect(screen.queryByRole('group', { name: 'Keys' })).toBeNull()
    expect(screen.getByText('click to capture')).toBeTruthy()
    act(() => t.pane()!.focus())
    expect(t.toggle()!.textContent).toBe('Capturing…')
    fireEvent.keyDown(t.pane()!, { key: 'a' })
    fireEvent.keyDown(t.pane()!, { key: 'Escape' })
    fireEvent.paste(t.pane()!, { clipboardData: { getData: () => 'b' } })
    await waitFor(() => expect(t.sent).toEqual([{ text: 'a' }, 'Escape', { text: 'b' }]))
    act(() => t.pane()!.blur())
    expect(t.toggle()!.textContent).toBe('Keyboard capture: On')
  })

  it('takes nothing typed in the composer', async () => {
    const t = await open()
    fireEvent.keyDown(screen.getByLabelText('Message'), { key: 'a' })
    fireEvent.paste(screen.getByLabelText('Message'), { clipboardData: { getData: () => 'b' } })
    await t.settle()
    expect(t.sent).toEqual([])
  })

  it('keeps the keys of the browser, and copies a selection with Ctrl+C', async () => {
    const t = await open()
    expect(fireEvent.keyDown(t.pane()!, { key: 'r', metaKey: true })).toBe(true)
    const selection = document.createElement('div')
    selection.className = 'xterm-selection'
    selection.append(document.createElement('div'))
    t.pane()!.append(selection)
    expect(fireEvent.keyDown(t.pane()!, { key: 'c', ctrlKey: true })).toBe(true)
    await t.settle()
    expect(t.sent).toEqual([])
    selection.remove()
    expect(fireEvent.keyDown(t.pane()!, { key: 'c', ctrlKey: true })).toBe(false)
  })

  it('switched off gives the key bar and takes no keys, also after opening again', async () => {
    const t = await open()
    const area = t.pane()!
    fireEvent.click(t.toggle()!)
    expect(t.pane()).toBeNull()
    expect(screen.getByRole('group', { name: 'Keys' })).toBeTruthy()
    fireEvent.keyDown(area, { key: 'a' })
    await t.settle()
    expect(t.sent).toEqual([])
    expect(localStorage.getItem('zuis-key-capture')).toBe('0')
  })

  it('is not offered on a phone or beside the transcript', async () => {
    wide = false
    const t = await open()
    expect([t.pane(), t.toggle()]).toEqual([null, null])
    expect(screen.getByRole('group', { name: 'Keys' })).toBeTruthy()
  })

  it('goes with the Terminal view', async () => {
    const t = await open()
    act(() => t.pane()!.focus())
    fireEvent.click(screen.getByRole('button', { name: 'transcript' }))
    expect([t.pane(), t.toggle()]).toEqual([null, null])
    fireEvent.click(screen.getByRole('button', { name: 'terminal' }))
    expect(t.toggle()!.textContent).toBe('Keyboard capture: On')
  })
})
