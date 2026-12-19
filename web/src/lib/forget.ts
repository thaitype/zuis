import { saveDraft } from './promptDraft'
import { clearHistory } from './promptHistory'
import { setStoredView } from './viewMode'

/** A new bot with the name of a removed one starts clean. */
export function forgetBot(name: string): void {
  clearHistory(name)
  saveDraft(name, '')
  setStoredView(name, null)
}
