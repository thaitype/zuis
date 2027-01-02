import createClient from 'openapi-fetch'
import type { paths } from '../../../api/schema'
import type { ErrorEnvelope, KeyItem, TeamsDoc, Transcript } from './types'
import type { AuthSession, AuthStatus, BotQueue, EditedProfile, NodeSettings, ProfileEdit, BotInfo, BotRemoved, Health, LogPage, LogsQuery, NewProfile, RuntimeInfo, Screen, SendResult, StartBot } from './types'

export class ApiError extends Error {
  readonly code: string
  readonly status: number
  constructor(status: number, code: string, message: string) {
    super(message)
    this.status = status
    this.code = code
  }
}

export type Fetch = (request: Request) => Promise<Response>

/** `body` is not the envelope when something between here and zuisd answered. */
function toError(status: number, body: Partial<ErrorEnvelope> | undefined): ApiError {
  const error = body?.error
  return new ApiError(status, error?.code ?? 'internal', error?.message ?? `zuisd answered ${status}`)
}

/** Which of the newer routes the UI may ask for. */
export interface Served {
  /** The events socket, at the page's own address. When not, the page polls. */
  events: boolean
}

/** The mock answers everything. */
export const EVERYTHING: Served = { events: false }
export const ZUISD: Served = { events: true }

export function createApi(fetch: Fetch, baseUrl: string, served: Served = EVERYTHING) {
  // The CSRF value of the session (@ref SERVER-8): in memory only, and sent with every write.
  let csrf: string | null = null
  const send: Fetch = (request) => {
    // zuisd refuses a POST that is not labelled as JSON, with or without a body.
    if (request.method === 'POST') request.headers.set('Content-Type', 'application/json')
    if (csrf && request.method !== 'GET' && request.method !== 'HEAD') request.headers.set('X-Zuis-CSRF', csrf)
    return fetch(request)
  }
  const client = createClient<paths>({ baseUrl, fetch: send })

  async function unwrap<T>(call: Promise<{ data?: T; error?: ErrorEnvelope; response: Response }>): Promise<T> {
    const { data, error, response } = await call
    if (!response.ok) throw toError(response.status, error)
    return data as T
  }

  const at = (name: string) => ({ path: { name } })

  /** Takes the session that an answer says the browser has. */
  const taking = (session: AuthSession): AuthSession => {
    csrf = session.csrf ?? null
    return session
  }

  return {
    served,
    health: () => unwrap<Health>(client.GET('/v1/health/engines')),
    /** Who this browser is. Refused with `setup_needed` or `unauthenticated` when nobody. */
    authStatus: () => unwrap<AuthStatus>(client.GET('/v1/auth/status')),
    session: async () => taking(await unwrap<AuthSession>(client.GET('/v1/auth/session'))),
    login: async (password: string) =>
      taking(await unwrap<AuthSession>(client.POST('/v1/auth/login', { body: { password } }))),
    setup: async (code: string, password: string) =>
      taking(await unwrap<AuthSession>(client.POST('/v1/auth/setup', { body: { code, password } }))),
    /** The first password (no `current`, a signed-in browser), or a new one. */
    setPassword: async (next: string, current?: string) => {
      await unwrap<void>(client.POST('/v1/auth/password', { body: { new: next, ...(current ? { current } : {}) } }))
    },
    logout: async () => {
      await unwrap<void>(client.POST('/v1/auth/logout', { body: undefined }))
      csrf = null
    },
    /** Every page of the list. */
    async bots(): Promise<BotInfo[]> {
      const all: BotInfo[] = []
      let after: string | undefined
      for (;;) {
        const page = await unwrap(client.GET('/v1/bots', { params: { query: { after } } }))
        all.push(...page.items)
        // A cursor that does not move would never end.
        if (!page.next || page.next === after) return all
        after = page.next
      }
    },
    /** `runtime` is `local` (zuisd's default) or `docker`. */
    createBot: (name: string, profile: string, runtime?: string) =>
      unwrap<BotInfo>(client.POST('/v1/bots', { body: { name, profile, ...(runtime ? { runtime } : {}) } })),
    /** Where bots can run, and whether each place can be used now. */
    runtimes: async (): Promise<RuntimeInfo[]> => (await unwrap(client.GET('/v1/runtimes'))).items,
    start: (name: string, body: StartBot) =>
      unwrap<BotInfo>(client.POST('/v1/bots/{name}/start', { params: at(name), body })),
    stop: (name: string) => unwrap<BotInfo>(client.POST('/v1/bots/{name}/stop', { params: at(name) })),
    /** `undefined` for a 204; else what the runtime left behind (a docker volume). */
    remove: (name: string): Promise<BotRemoved | undefined> =>
      unwrap<BotRemoved | undefined>(client.DELETE('/v1/bots/{name}', { params: { ...at(name), query: { force: true } } })),
    /** Without a mode, the bot's default (@ref CORE-14). */
    send: (name: string, text: string, mode?: 'queue' | 'steer' | 'now') =>
      unwrap<SendResult>(client.POST('/v1/bots/{name}/messages', { params: at(name), body: { text, mode } })),
    interrupt: (name: string) => unwrap<void>(client.POST('/v1/bots/{name}/interrupt', { params: at(name), body: undefined })),
    /** What waits for a bot (@ref SERVER-11). */
    queue: (name: string) => unwrap<BotQueue>(client.GET('/v1/bots/{name}/queue', { params: at(name) })),
    deleteQueued: (name: string, id: number) =>
      unwrap<void>(client.DELETE('/v1/bots/{name}/queue/{id}', { params: { path: { name, id } } })),
    clearQueue: (name: string) => unwrap<void>(client.DELETE('/v1/bots/{name}/queue', { params: at(name) })),
    /** `before` is the message it goes before, or null for the end. */
    moveQueued: (name: string, id: number, before: number | null) =>
      unwrap<BotQueue>(client.POST('/v1/bots/{name}/queue/{id}/move', { params: { path: { name, id } }, body: { before } })),
    resize: (name: string, size: { cols: number; rows: number }) =>
      unwrap<void>(client.POST('/v1/bots/{name}/resize', { params: at(name), body: size })),
    keys: (name: string, keys: KeyItem[], epoch: number) =>
      unwrap<void>(client.POST('/v1/bots/{name}/keys', { params: at(name), body: { keys, epoch } })),
    /** With colour codes: what the pane shows, or `lines` rows back from there. */
    screen: (name: string, lines?: number) =>
      unwrap<Screen>(
        client.GET('/v1/bots/{name}/screen', {
          params: { ...at(name), query: { format: 'ansi', source: lines ? 'recent' : 'visible', lines } },
        }),
      ),
    /** A page of the send log (@ref SERVER-6). A wrong `epoch` is refused with `logs_reset`. */
    logs: (query: LogsQuery) => unwrap<LogPage>(client.GET('/v1/logs', { params: { query } })),
    profiles: async () => (await unwrap(client.GET('/v1/profiles'))).items,

    addProfile: (profile: NewProfile) => unwrap(client.POST('/v1/profiles', { body: profile })),
    editProfile: (name: string, edit: ProfileEdit) =>
      unwrap<EditedProfile>(client.PUT('/v1/profiles/{name}', { params: at(name), body: edit })),
    settings: () => unwrap<NodeSettings>(client.GET('/v1/settings')),
    putSettings: (settings: NodeSettings) => unwrap<NodeSettings>(client.PUT('/v1/settings', { body: settings })),
    removeProfile: (name: string) => unwrap<void>(client.DELETE('/v1/profiles/{name}', { params: at(name) })),
    async transcript(name: string, limit: number, offset: number): Promise<Transcript> {
      const window = await unwrap(
        client.GET('/v1/bots/{name}/transcript', { params: { ...at(name), query: { limit, offset } } }),
      )
      return { ...window, session_id: window.session_id ?? null }
    },
    /** Every turn from position `since` on. */
    async transcriptSince(name: string, since: number): Promise<Transcript> {
      const window = await unwrap(
        client.GET('/v1/bots/{name}/transcript', { params: { ...at(name), query: { since } } }),
      )
      return { ...window, session_id: window.session_id ?? null }
    },
    sessions: async (name: string) =>
      (await unwrap(client.GET('/v1/bots/{name}/sessions', { params: at(name) }))).items,
    teams: () => unwrap<TeamsDoc>(client.GET('/v1/teams')),
    putTeams: ({ version, rev, teams }: TeamsDoc) =>
      unwrap<TeamsDoc>(client.PUT('/v1/teams', { body: { version, rev, teams } })),
  }
}

export type Api = ReturnType<typeof createApi>
