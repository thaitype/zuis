import { useSyncExternalStore } from 'react'
import { readFlag, writeFlag } from './storage'

const EVENT = 'zuis-composer-prefs'

function subscribe(changed: () => void) {
  window.addEventListener(EVENT, changed)
  window.addEventListener('storage', changed)
  return () => {
    window.removeEventListener(EVENT, changed)
    window.removeEventListener('storage', changed)
  }
}

function flag(key: string, fallback: boolean) {
  const get = () => readFlag(key, fallback)
  return {
    useValue: () => useSyncExternalStore(subscribe, get),
    set(value: boolean) {
      writeFlag(key, value)
      window.dispatchEvent(new Event(EVENT))
    },
  }
}

export const enterToSend = flag('zuis-enter-to-send', true)
export const fullWidth = flag('zuis-composer-full-width', false)

/** ⌘+Enter or Ctrl+Enter sends, whatever the setting. */
export const isSendChord = (e: { key: string; metaKey: boolean; ctrlKey: boolean; shiftKey: boolean }) =>
  e.key === 'Enter' && !e.shiftKey && (e.metaKey || e.ctrlKey)

/** A key an input method is still using (Thai, Japanese…) must not send. */
export const isImeKey = (e: { nativeEvent: KeyboardEvent }) => e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229
