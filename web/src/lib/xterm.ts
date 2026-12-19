import { Unicode11Addon } from '@xterm/addon-unicode11'
import { Terminal } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'

export interface Term {
  /** `done` is called once the text is on the page. */
  write(data: string, done: () => void): void
  resize(cols: number, rows: number): void
  dispose(): void
}

/** A terminal that only shows: it takes no typing and keeps no history. */
export function createTerm(host: HTMLElement, cols: number, rows: number): Term {
  const term = new Terminal({
    cols,
    rows,
    scrollback: 0,
    disableStdin: true,
    // The Unicode version is chosen through an API still marked as proposed.
    allowProposedApi: true,
    fontSize: 12,
    fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
    // The background is painted by what holds it: see index.css.
    theme: { foreground: getComputedStyle(host).getPropertyValue('--terminal-fg').trim() || undefined },
  })
  term.loadAddon(new Unicode11Addon())
  term.unicode.activeVersion = '11'
  term.open(host)
  return {
    write: (data, done) => term.write(data, () => requestAnimationFrame(() => requestAnimationFrame(done))),
    resize: (c, r) => term.resize(c, r),
    dispose: () => term.dispose(),
  }
}
