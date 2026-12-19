import type { Turn } from '@/api/types'

export interface GrowingList {
  session: string | null
  /** By position from the start of the session, which does not change. */
  byIndex: ReadonlyMap<number, Turn>
  total: number
}

export const EMPTY_LIST: GrowingList = { session: null, byIndex: new Map(), total: 0 }

/** Adds a window asked with `offset` turns skipped from the end. Another session starts over. */
export function mergeWindow(
  prev: GrowingList,
  window: { session_id: string | null; turns: Turn[]; total: number },
  offset: number,
): GrowingList {
  const base = window.session_id === prev.session ? prev : EMPTY_LIST
  const byIndex = new Map(base.byIndex)
  const start = window.total - offset - window.turns.length
  window.turns.forEach((turn, i) => byIndex.set(start + i, turn))
  return { session: window.session_id, byIndex, total: window.total }
}

/** Earlier turns of a session that is no longer shown are dropped. */
export function addEarlier(list: GrowingList, window: Parameters<typeof mergeWindow>[1], offset: number): GrowingList {
  return window.session_id === list.session ? mergeWindow(list, window, offset) : list
}

export function entries(list: GrowingList): [number, Turn][] {
  return [...list.byIndex].sort(([a], [b]) => a - b)
}

/** The `offset` that asks for the turns before the oldest one here; `null` if there are none. */
export function earlierOffset(list: GrowingList): number | null {
  if (list.byIndex.size === 0) return null
  const oldest = Math.min(...list.byIndex.keys())
  return oldest > 0 ? list.total - oldest : null
}

/**
 * The first position that is missing between the oldest turn here and the
 * newest: more arrived between two reads than one window holds.
 */
export function firstGap(list: GrowingList): number | null {
  const held = entries(list)
  const after = held.findIndex(([index], i) => i > 0 && index !== held[i - 1][0] + 1)
  return after < 0 ? null : held[after - 1][0] + 1
}
