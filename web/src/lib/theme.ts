import { useSyncExternalStore } from 'react'
import { read, write } from './storage'

const KEY = 'zuis-theme'
export type Theme = 'dark' | 'light'

function initial(): Theme {
  const stored = read(KEY)
  if (stored === 'dark' || stored === 'light') return stored
  return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
}

let current: Theme | null = null
const listeners = new Set<() => void>()

export function getTheme(): Theme {
  current ??= initial()
  return current
}

export function applyTheme(theme: Theme): void {
  document.documentElement.classList.toggle('dark', theme === 'dark')
}

export function toggleTheme(): void {
  current = getTheme() === 'dark' ? 'light' : 'dark'
  applyTheme(current)
  write(KEY, current)
  listeners.forEach((listener) => listener())
}

export function useTheme(): Theme {
  return useSyncExternalStore((listener) => {
    listeners.add(listener)
    return () => listeners.delete(listener)
  }, getTheme)
}
