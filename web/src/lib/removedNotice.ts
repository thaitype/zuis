import { useSyncExternalStore } from 'react'

/** What a remove left behind: said once after the bot's page is gone, until it is dismissed. */
export interface RemovedNotice {
  bot: string
  volume: string
  /** `false` when the volume was already gone. */
  kept: boolean
}

let current: RemovedNotice | null = null
const listeners = new Set<() => void>()

export function showRemoved(notice: RemovedNotice | null): void {
  current = notice
  listeners.forEach((changed) => changed())
}

export const useRemovedNotice = (): RemovedNotice | null =>
  useSyncExternalStore(
    (changed) => {
      listeners.add(changed)
      return () => listeners.delete(changed)
    },
    () => current,
  )
