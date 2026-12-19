import { useSyncExternalStore } from 'react'
import { readFlag, writeFlag } from './storage'

/** One switch for all bots: may keys typed at the terminal go to the bot? */
const KEY = 'zuis-key-capture'
const listeners = new Set<() => void>()

export function setKeyCapture(on: boolean): void {
  writeFlag(KEY, on)
  listeners.forEach((changed) => changed())
}

export const useKeyCapture = (): boolean =>
  useSyncExternalStore(
    (changed) => {
      listeners.add(changed)
      return () => listeners.delete(changed)
    },
    () => readFlag(KEY, true),
  )
