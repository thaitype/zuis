// Shapes zuisd does not serve yet. Each goes away when `api/openapi.json` has it.

export interface BotExtras {
  /** RFC 3339: the last delivered message or status change. */
  last_active_at?: string | null
}

export interface ToolCall {
  id: string
  name: string
  input?: unknown
  result?: string | null
  is_error?: boolean
}

export interface Turn {
  /** `human`, `agent`, `event` or `compact_summary`. */
  role: string
  timestamp?: string | null
  text?: string | null
  thinking?: string | null
  tools: ToolCall[]
}

/** `GET /v1/bots/{name}/transcript?limit=&offset=`: a window counted from the end. */
export interface Transcript {
  session_id: string | null
  turns: Turn[]
  total: number
}

/** `GET /v1/bots/{name}/sessions` */
export interface SessionInfo {
  id: string
  name: string
  last_activity: string
  is_active: boolean
}

export interface Team {
  id: string
  name: string
  /** Bot names. */
  members: string[]
}

/** `GET /v1/teams`; `PUT` replaces it and answers 409 when `rev` is old. */
export interface TeamsDoc {
  version: number
  rev: number
  teams: Team[]
}
