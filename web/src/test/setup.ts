import { cleanup } from '@testing-library/react'
import { afterEach, vi } from 'vitest'

window.matchMedia ??= (query: string) =>
  ({ matches: false, media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList

afterEach(() => {
  cleanup()
  localStorage.clear()
})

// jsdom cannot draw an xterm. This one shows the text as it is and keeps what was written.
export const written: string[] = []
vi.mock('@/lib/xterm', () => ({
  createTerm: (host: HTMLElement) => ({
    write: (data: string, done: () => void) => {
      written.push(data)
      host.textContent = data.replace('\x1b[?25l\x1bc', '')
      done()
    },
    resize: () => {},
    dispose: () => host.replaceChildren(),
  }),
}))
