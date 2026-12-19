// Shapes zuisd does not serve yet. Each goes away when `api/openapi.json` has it.

export interface BotExtras {
  /** RFC 3339: the last delivered message or status change. */
  last_active_at?: string | null
}
