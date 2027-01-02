import type { BotInfo as ApiBotInfo, BotStatus, ProfileInfo, SendResult, StatusReason } from '../../../api/types'
import type { components, paths } from '../../../api/schema'

type Schemas = components['schemas']

export type { BotStatus, SendResult, StatusReason }
export type BotInfo = ApiBotInfo
export type { ProfileInfo }
export type NewProfile = Schemas['CreateProfile']
export type ProfileEdit = Schemas['UpdateProfile']
export type EditedProfile = Schemas['UpdatedProfile']
export type NodeSettings = Schemas['Settings']
export type BotQueue = Schemas['Queue']
export type QueueMessage = Schemas['QueueMessage']
/** A place where bots can run, and whether one can be made there now (`GET /v1/runtimes`). */
export type RuntimeInfo = Schemas['RuntimeInfo']
export type RunAs = Schemas['RunAsInfo']
/** What a remove left behind: the answer of `DELETE /v1/bots/{name}` when it is not a 204. */
export type BotRemoved = Schemas['BotRemoved']
export type Screen = Schemas['Screen']
export type Health = Schemas['Health']
export type StartBot = Schemas['StartBot']
export type ToolCall = Schemas['ToolCall']
export type Turn = Schemas['Turn']
// zuisd always sends it, as null when there is none.
export type Transcript = Schemas['Transcript'] & { session_id: string | null }
export type SessionInfo = Schemas['SessionInfo']
/** Who this browser is (`GET /v1/auth/session`). */
export type AuthSession = Schemas['AuthSession']
export type AuthStatus = Schemas['AuthStatus']
export type ErrorEnvelope = Schemas['ErrorEnvelope']
export type BotEvent = Schemas['Event']
export type KeyItem = Schemas['KeyItem']
export type Team = Schemas['Team']
/** Read and written as one document; a write with an old `rev` is refused. */
export type TeamsDoc = Schemas['TeamsDoc']
export type LogPage = Schemas['LogPage']
export type LogsQuery = NonNullable<paths['/v1/logs']['get']['parameters']['query']>
