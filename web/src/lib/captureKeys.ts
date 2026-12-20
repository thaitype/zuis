import type { KeyItem } from '@/api/types'

type Pressed = Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'metaKey' | 'shiftKey'>

const NAMED: Record<string, string> = {
  Enter: 'Enter',
  Backspace: 'Backspace',
  Tab: 'Tab',
  Escape: 'Escape',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
}
/** These have a name only when no other key is held. */
const BARE = /^(Delete|Insert|Home|End|PageUp|PageDown|F([1-9]|1[0-2]))$/
/** The named keys that zuis also takes with Alt. */
const WITH_ALT = new Set(['Enter', 'Backspace', 'Up', 'Down', 'Left', 'Right'])

/** What a key press types into the pane; `null` leaves it to the browser. */
export function keyFromEvent({ key, ctrlKey, altKey, metaKey, shiftKey }: Pressed): KeyItem | null {
  if (metaKey) return null
  if (ctrlKey) {
    // Ctrl+V also pastes: sending the key too would type the clipboard twice.
    const letter = key.toLowerCase()
    return /^[a-z]$/.test(letter) && letter !== 'v' ? `C-${letter}` : null
  }
  const name = NAMED[key] ?? (BARE.test(key) ? key : undefined)
  if (altKey) {
    if (name) return WITH_ALT.has(name) ? `M-${name}` : null
    // Letters only: with Option a Mac composes other characters.
    return /^[a-z]$/i.test(key) ? `M-${key}` : null
  }
  if (shiftKey) {
    if (key === 'Tab') return 'BackTab'
    // As in the composer: a new line, which does not send.
    if (key === 'Enter') return 'M-Enter'
    // Shift+Insert pastes, and the others have no name with Shift.
    if (BARE.test(key)) return null
  }
  if (name) return name
  return key.length === 1 ? { text: key } : null
}

/** A request holds at most this many items, and this much text. */
const MAX_ITEMS = 64
export const MAX_PASTE_CHARS = 10_000
/** zuisd refuses it for some bots, and with it the whole request. */
const ALONE = 'C-z'

/**
 * Pasted text as typed: a line break is Alt+Enter, which does not send the
 * message. `null` for a paste too large, which is not cut short.
 */
export function itemsFromText(text: string): KeyItem[] | null {
  if (text.length > MAX_PASTE_CHARS) return null
  const items: KeyItem[] = []
  text.split('\n').forEach((line, i) => {
    if (i > 0) items.push('M-Enter')
    // zuisd takes no control character in a text.
    const clean = line.replaceAll('\t', ' ').replace(/\p{Cc}/gu, '')
    if (clean) items.push({ text: clean })
  })
  return items
}

/** Takes the next request's worth of items off the front of `waiting`, joining texts. */
export function takeRequest(waiting: KeyItem[]): KeyItem[] {
  const request: KeyItem[] = []
  let chars = 0
  while (waiting.length > 0) {
    const item = waiting[0]
    if (item === ALONE && request.length > 0) break
    const last = request.at(-1)
    if (typeof item === 'string') {
      if (request.length === MAX_ITEMS) break
      request.push(item)
    } else {
      const joins = typeof last === 'object'
      if (chars + item.text.length > MAX_PASTE_CHARS || (!joins && request.length === MAX_ITEMS)) break
      chars += item.text.length
      if (joins) request[request.length - 1] = { text: last.text + item.text }
      else request.push(item)
    }
    waiting.shift()
    if (item === ALONE) break
  }
  return request
}

/**
 * Sends one request at a time, so keys arrive in the order typed; what is typed
 * meanwhile goes together in the next. After a failure the rest is dropped: it
 * was typed for a screen that did not come.
 */
export function keyQueue(send: (items: KeyItem[]) => Promise<unknown>, failed: (error: unknown) => void) {
  const waiting: KeyItem[] = []
  let sending = false
  async function drain() {
    sending = true
    while (waiting.length > 0) {
      const request = takeRequest(waiting)
      try {
        await send(request)
      } catch (error) {
        failed(error)
        // A refused Ctrl+Z went alone: nothing after it depends on it.
        if (request[0] !== ALONE) waiting.length = 0
      }
    }
    sending = false
  }
  return (items: KeyItem[]) => {
    waiting.push(...items)
    if (!sending) void drain()
  }
}
