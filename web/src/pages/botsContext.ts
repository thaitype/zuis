import { useOutletContext } from 'react-router'
import type { BotInfo } from '@/api/types'

export interface BotsContext {
  bots: BotInfo[]
  loaded: boolean
  addBot: () => void
}

export const useBotsContext = () => useOutletContext<BotsContext>()
