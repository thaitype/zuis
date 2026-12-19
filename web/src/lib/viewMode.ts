import { read, write } from './storage'

export type View = 'transcript' | 'terminal'

const key = (bot: string) => `zuis-bot-view:${bot}`

export const getStoredView = (bot: string): View => (read(key(bot)) === 'terminal' ? 'terminal' : 'transcript')
export const setStoredView = (bot: string, view: View | null): void => write(key(bot), view)

/**
 * What one open bot shows. `temporary` is the switch to the Terminal made for a
 * blocked bot; it is never stored.
 */
export interface ViewState {
  chosen: View
  temporary: boolean
  blocked: boolean
}

export const initialView = (chosen: View): ViewState => ({ chosen, temporary: false, blocked: false })

/** Only the change into blocked switches, so a person can go back while it is still blocked. */
export function onBlocked(state: ViewState, blocked: boolean): ViewState {
  if (blocked === state.blocked) return state
  return { ...state, blocked, temporary: blocked && state.chosen === 'transcript' }
}

/** A view a person picks stays when the bot is no longer blocked. */
export const onChoose = (state: ViewState, chosen: View): ViewState => ({ ...state, chosen, temporary: false })

export const shownView = (state: ViewState): View => (state.temporary ? 'terminal' : state.chosen)
