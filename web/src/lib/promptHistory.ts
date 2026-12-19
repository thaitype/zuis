import { read, write } from './storage'

export const MAX_ENTRIES = 50

const key = (bot: string) => `zuis-prompt-history:${bot}`

/** Oldest first. */
export function loadHistory(bot: string): string[] {
  try {
    const value: unknown = JSON.parse(read(key(bot)) ?? '[]')
    return Array.isArray(value) && value.every((v) => typeof v === 'string') ? value : []
  } catch {
    return []
  }
}

export function saveHistory(bot: string, prompt: string): void {
  const current = loadHistory(bot)
  const trimmed = prompt.trim()
  if (trimmed === '' || trimmed === current.at(-1)) return
  write(key(bot), JSON.stringify([...current, trimmed].slice(-MAX_ENTRIES)))
}

export const clearHistory = (bot: string): void => write(key(bot), null)

/** ↑ goes to older entries. */
export function navPrev(history: string[], index: number | null): { index: number | null; text: string } {
  if (history.length === 0) return { index: null, text: '' }
  const next = index === null ? history.length - 1 : Math.max(0, index - 1)
  return { index: next, text: history[next] }
}

/** ↓ goes to newer entries, and past the newest to an empty box. */
export function navNext(history: string[], index: number | null): { index: number | null; text: string } {
  if (index === null || index >= history.length - 1) return { index: null, text: '' }
  return { index: index + 1, text: history[index + 1] }
}
