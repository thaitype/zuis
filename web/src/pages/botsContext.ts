import { useOutletContext } from 'react-router'
import type { BotInfo } from '@/api/types'

export interface BotsContext {
  bots: BotInfo[]
  loaded: boolean
  addBot: () => void
  /** The list beside the bot; absent on a phone, where there is none. */
  listPanel?: { collapsed: boolean; toggle: () => void }
}

export const useBotsContext = () => useOutletContext<BotsContext>()
