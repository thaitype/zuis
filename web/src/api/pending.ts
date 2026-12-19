// Shapes zuisd does not serve yet. Each goes away when `api/openapi.json` has it.

export interface BotExtras {
  /** RFC 3339: the last delivered message or status change. */
  last_active_at?: string | null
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
