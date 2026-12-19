import { describe, expect, it } from 'vitest'
import type { KeyItem } from '@/api/types'
import { itemsFromText, keyFromEvent, keyQueue, takeRequest } from './captureKeys'

const press = (key: string, held: Partial<Record<'ctrlKey' | 'altKey' | 'metaKey' | 'shiftKey', boolean>> = {}) =>
  keyFromEvent({ key, ctrlKey: false, altKey: false, metaKey: false, shiftKey: false, ...held })

describe('a key press', () => {
  it('has the name zuis gives the key', () => {
    const named = ['Enter', 'Backspace', 'Tab', 'Escape', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight']
    expect(named.map((k) => press(k))).toEqual(['Enter', 'Backspace', 'Tab', 'Escape', 'Up', 'Down', 'Left', 'Right'])
    expect(press('Tab', { shiftKey: true })).toBe('BackTab')
    expect(press('c', { ctrlKey: true })).toBe('C-c')
    expect(press('Z', { ctrlKey: true })).toBe('C-z')
  })

  it('types a printable character as text', () => {
    expect(['a', 'A', '?', ' ', 'ก'].map((k) => press(k))).toEqual([{ text: 'a' }, { text: 'A' }, { text: '?' }, { text: ' ' }, { text: 'ก' }])
  })

  it('leaves the rest to the browser', () => {
    expect([press('v', { ctrlKey: true }), press('V', { ctrlKey: true }), press('1', { ctrlKey: true })]).toEqual([null, null, null])
    expect([press('r', { metaKey: true }), press('a', { altKey: true }), press('Shift'), press('F5')]).toEqual([null, null, null, null])
  })
})

describe('a paste', () => {
  it('breaks lines without sending, and holds no control character', () => {
    expect(itemsFromText('a b\r\n\tEnter\u0007\u0085\n')).toEqual([{ text: 'a b' }, 'M-Enter', { text: ' Enter' }, 'M-Enter'])
  })

  it('is refused whole when too large', () => {
    expect(itemsFromText('x'.repeat(10_000))).toHaveLength(1)
    expect(itemsFromText('x'.repeat(10_001))).toBeNull()
  })
})

const all = (waiting: KeyItem[]) => {
  const requests: KeyItem[][] = []
  while (waiting.length) requests.push(takeRequest(waiting))
  return requests
}

describe('requests', () => {
  it('joins texts that follow each other', () => {
    expect(all([{ text: 'a' }, { text: 'b' }, 'Enter', { text: 'c' }])).toEqual([[{ text: 'ab' }, 'Enter', { text: 'c' }]])
  })

  it('holds at most 64 items', () => {
    const requests = all(Array.from({ length: 130 }, () => 'Up'))
    expect(requests.map((r) => r.length)).toEqual([64, 64, 2])
    expect(all([...Array.from({ length: 64 }, () => 'Up'), { text: 'a' }]).map((r) => r.length)).toEqual([64, 1])
  })

  it('holds at most 10000 characters of text', () => {
    const requests = all([{ text: 'x'.repeat(6000) }, 'Enter', { text: 'y'.repeat(6000) }])
    expect(requests.map((r) => r.length)).toEqual([2, 1])
  })

  it('puts Ctrl+Z alone, which may be refused', () => {
    expect(all(['Up', 'C-z', 'Down'])).toEqual([['Up'], ['C-z'], ['Down']])
  })
})

describe('the queue', () => {
  const settle = () => new Promise((ok) => setTimeout(ok))

  function queue(refuse: (items: KeyItem[]) => boolean) {
    const sent: KeyItem[][] = []
    const failures: unknown[] = []
    let running = 0
    const push = keyQueue(
      async (items) => {
        expect(running++).toBe(0)
        await settle()
        running--
        sent.push(items)
        if (refuse(items)) throw new Error('refused')
      },
      (e) => failures.push(e),
    )
    return { push, sent, failures }
  }

  const drained = async () => {
    for (let i = 0; i < 6; i++) await settle()
  }

  it('sends one request at a time, in order, with what was typed meanwhile', async () => {
    const q = queue(() => false)
    q.push([{ text: 'a' }])
    q.push([{ text: 'b' }])
    q.push([{ text: 'c' }])
    await drained()
    expect(q.sent).toEqual([[{ text: 'a' }], [{ text: 'bc' }]])
  })

  it('drops what waits after a failure, but not after a refused Ctrl+Z', async () => {
    const q = queue((items) => items[0] === 'Up' || items[0] === 'C-z')
    q.push(['Up'])
    q.push(['Down'])
    await drained()
    q.push(['C-z'])
    q.push(['Left'])
    await drained()
    expect(q.sent).toEqual([['Up'], ['C-z'], ['Left']])
    expect(q.failures).toHaveLength(2)
  })
})
