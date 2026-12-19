import { describe, expect, it } from 'vitest'
import type { Turn } from '@/api/pending'
import { addEarlier, earlierOffset, EMPTY_LIST, entries, mergeWindow } from './mergeWindow'

const all: Turn[] = Array.from({ length: 10 }, (_, i) => ({ role: 'agent', text: `${i}`, tools: [] }))
const window = (total: number, offset: number, limit: number, session = 's') => ({
  session_id: session,
  total,
  turns: all.slice(Math.max(0, total - offset - limit), total - offset),
})
const texts = (list: typeof EMPTY_LIST) => entries(list).map(([, t]) => t.text)

describe('paging the transcript', () => {
  it('joins the newest turns with earlier ones without doubles', () => {
    let list = mergeWindow(EMPTY_LIST, window(8, 0, 3), 0)
    expect(earlierOffset(list)).toBe(3)
    list = mergeWindow(list, window(8, 3, 3), 3)
    // Two turns arrive; the same positions are not added twice.
    list = mergeWindow(list, window(10, 0, 3), 0)
    expect(texts(list)).toEqual(['2', '3', '4', '5', '6', '7', '8', '9'])
    list = mergeWindow(list, window(10, earlierOffset(list)!, 3), earlierOffset(list)!)
    expect(texts(list)).toEqual(all.map((t) => t.text))
    expect(earlierOffset(list)).toBeNull()
  })

  it('drops earlier turns of a session no longer shown', () => {
    const now = mergeWindow(EMPTY_LIST, window(2, 0, 3, 'other'), 0)
    expect(addEarlier(now, window(8, 3, 3), 3)).toBe(now)
  })

  it('starts over for another session', () => {
    const first = mergeWindow(EMPTY_LIST, window(8, 0, 3), 0)
    expect(texts(mergeWindow(first, window(2, 0, 3, 'other'), 0))).toEqual(['0', '1'])
  })
})
