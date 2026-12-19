import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApi } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createMock } from '@/mock/server'
import { App } from './App'

/** A cell of 8 by 16 pixels, whatever the screen holds. */
let box = { width: 800, height: 480 }
const resized = new Set<() => void>()
let socket: { onopen?: () => void; onclose?: () => void }

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  box = { width: 800, height: 480 }
  resized.clear()
  window.matchMedia = (query: string) =>
    ({ matches: query.includes('768'), media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList
  vi.stubGlobal(
    'ResizeObserver',
    class {
      changed: () => void
      constructor(changed: () => void) {
        this.changed = changed
      }
      observe(el: Element) {
        if (el.classList.contains('overflow-auto')) resized.add(this.changed)
      }
      disconnect() {
        resized.delete(this.changed)
      }
    },
  )
  vi.stubGlobal(
    'WebSocket',
    class {
      onopen?: () => void
      constructor() {
        // eslint-disable-next-line @typescript-eslint/no-this-alias
        socket = this
      }
      close() {}
    },
  )
  let grid = { cols: 120, rows: 40 }
  const measured = (read: (size: { width: number; height: number }) => number) => ({
    configurable: true,
    get(this: HTMLElement) {
      if (this.classList.contains('xterm-screen')) return read({ width: grid.cols * 8, height: grid.rows * 16 })
      return this.classList.contains('overflow-auto') ? read(box) : 0
    },
  })
  Object.defineProperties(HTMLElement.prototype, {
    offsetWidth: measured((s) => s.width),
    offsetHeight: measured((s) => s.height),
  })
  onScreen = (next) => (grid = next)
})
let onScreen: (grid: { cols: number; rows: number }) => void

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  delete (HTMLElement.prototype as { offsetWidth?: number }).offsetWidth
  delete (HTMLElement.prototype as { offsetHeight?: number }).offsetHeight
})

const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms))

async function open() {
  const mock = createMock({ delay: 0 })
  const sent: string[] = []
  const refuse = { next: false }
  render(
    <ApiContext.Provider
      value={createApi(
        async (request: Request) => {
          if (request.url.endsWith('/resize')) {
            const { cols, rows } = await request.clone().json()
            sent.push(`${cols}x${rows}`)
            if (refuse.next) return new Response('{}', { status: 502 })
          }
          const response = await mock.fetch(request)
          if (request.url.includes('/screen')) onScreen(await response.clone().json())
          return response
        },
        'http://zuis.test',
        { events: true },
      )}
    >
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/bots/docs-bot']}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>
    </ApiContext.Provider>,
  )
  await pass(100)
  const view = async (name: string) => {
    fireEvent.click(screen.getByRole('button', { name }))
    await pass(100)
  }
  const widen = async (width: number, height = box.height) => {
    box = { width, height }
    act(() => resized.forEach((changed) => changed()))
    await pass(100)
  }
  // Started again by someone else: the page learns of it from the list.
  const restart = async () => {
    for (const [path, body] of [['stop', {}], ['start', {}]] as const) {
      await mock.fetch(new Request(`http://zuis.test/v1/bots/docs-bot/${path}`, { method: 'POST', body: JSON.stringify(body) }))
    }
    await pass(6000)
  }
  return { sent, refuse, view, widen, restart }
}

describe('the size of the pane', () => {
  it('is sent when the Terminal opens, once the box has held still', async () => {
    const t = await open()
    await pass(1000)
    expect(t.sent).toEqual([])
    await t.view('terminal')
    await pass(200)
    expect(t.sent).toEqual([])
    await pass(500)
    expect(t.sent).toEqual(['100x30'])
  })

  it('is sent again only when the rows or columns change', async () => {
    const t = await open()
    await t.view('terminal')
    await pass(600)
    await t.widen(804)
    await pass(600)
    expect(t.sent).toEqual(['100x30'])
    await t.widen(880)
    await pass(200)
    await t.widen(944)
    await pass(600)
    expect(t.sent).toEqual(['100x30', '118x30'])
  })

  it('stays within what zuisd takes', async () => {
    box = { width: 100, height: 4000 }
    const t = await open()
    await t.view('terminal')
    await pass(600)
    expect(t.sent).toEqual(['40x100'])
  })

  it('is not sent while the Terminal is not in view, and again on coming back', async () => {
    const t = await open()
    await t.view('terminal')
    await t.view('transcript')
    await pass(600)
    expect(t.sent).toEqual([])
    await t.view('terminal')
    await pass(600)
    await t.view('transcript')
    await t.view('terminal')
    await pass(600)
    expect(t.sent).toEqual(['100x30', '100x30'])
  })

  it('is not sent anew on coming back from the history', async () => {
    const t = await open()
    await t.view('terminal')
    await pass(600)
    await t.view('Earlier output')
    await t.view('Back to live')
    await pass(600)
    expect(t.sent).toEqual(['100x30'])
  })

  it('is sent again when the connection to zuisd comes back', async () => {
    const t = await open()
    await t.view('terminal')
    await act(async () => socket.onopen?.())
    await pass(600)
    expect(t.sent).toEqual(['100x30'])
    await act(async () => socket.onclose?.())
    await pass(1100)
    await act(async () => socket.onopen?.())
    await pass(600)
    expect(t.sent).toEqual(['100x30', '100x30'])
  })

  it('is sent again after a start', async () => {
    const t = await open()
    await t.view('terminal')
    await pass(600)
    await t.restart()
    await t.view('terminal')
    await pass(600)
    expect(t.sent).toEqual(['100x30', '100x30'])
  })

  it('is tried again at the next change after a failure', async () => {
    const t = await open()
    t.refuse.next = true
    await t.view('terminal')
    await pass(600)
    t.refuse.next = false
    await t.widen(800)
    await pass(600)
    expect(t.sent).toEqual(['100x30', '100x30'])
  })
})
