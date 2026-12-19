import type { BotInfo as ApiBotInfo, BotStatus, ProfileInfo, SendResult, StatusReason } from '../../../api/types'
import type { components } from '../../../api/schema'
import type { BotExtras } from './pending'

type Schemas = components['schemas']

export type { BotStatus, SendResult, StatusReason }
export type BotInfo = ApiBotInfo & BotExtras
export type { ProfileInfo }
export type NewProfile = Schemas['CreateProfile']
export type Screen = Schemas['Screen']
export type Health = Schemas['Health'] & { machine?: string }
export type StartBot = Schemas['StartBot']
