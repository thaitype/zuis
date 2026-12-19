import createClient from 'openapi-fetch'
import { readJson, write } from '../lib/storage'
import type { paths } from '../../../api/schema'
import type { Transcript } from './types'
import type { TeamsDoc } from './pending'
import type { BotInfo, Health, NewProfile, Screen, SendResult, StartBot } from './types'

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

function toError(status: number, body: unknown): ApiError {
  const error = (body as { error?: { code?: string; message?: string } } | undefined)?.error
  return new ApiError(status, error?.code ?? 'internal', error?.message ?? `zuisd answered ${status}`)
}

/** Which of the newer routes the UI may ask for. */
export interface Served {
  transcript: boolean
  sessions: boolean
  /** When not, teams are kept in this browser. */
  teams: boolean
  /** The events socket, at the page's own address. When not, the page polls. */
  events: boolean
}

/** The mock answers everything. */
export const EVERYTHING: Served = { transcript: true, sessions: true, teams: true, events: false }
export const ZUISD: Served = { transcript: false, sessions: false, teams: false, events: true }

const TEAMS_KEY = 'zuis-teams'
const NO_TEAMS: TeamsDoc = { version: 1, rev: 0, teams: [] }

export function createApi(fetch: Fetch, baseUrl: string, served: Served = EVERYTHING) {
  // zuisd refuses a POST that is not labelled as JSON, with or without a body.
  const send: Fetch = (request) => {
    if (request.method === 'POST') request.headers.set('Content-Type', 'application/json')
    return fetch(request)
  }
  const client = createClient<paths>({ baseUrl, fetch: send })

  async function unwrap<T>(call: Promise<{ data?: T; error?: unknown; response: Response }>): Promise<T> {
    const { data, error, response } = await call
    if (!response.ok) throw toError(response.status, error)
    return data as T
  }

  /** For the routes of `pending.ts`. */
  async function pending<T>(method: string, path: string, body?: unknown): Promise<T> {
    const response = await send(
      new Request(new URL(path, baseUrl), {
        method,
        headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body),
      }),
    )
    const text = await response.text()
    const parsed: unknown = text ? JSON.parse(text) : undefined
    if (!response.ok) throw toError(response.status, parsed)
    return parsed as T
  }

  const at = (name: string) => ({ path: { name } })

  return {
    served,
    health: () => unwrap<Health>(client.GET('/v1/health')),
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
    createBot: (name: string, profile: string) => unwrap<BotInfo>(client.POST('/v1/bots', { body: { name, profile } })),
    start: (name: string, body: StartBot) =>
      unwrap<BotInfo>(client.POST('/v1/bots/{name}/start', { params: at(name), body })),
    stop: (name: string) => unwrap<BotInfo>(client.POST('/v1/bots/{name}/stop', { params: at(name) })),
    remove: (name: string) =>
      unwrap<void>(client.DELETE('/v1/bots/{name}', { params: { ...at(name), query: { force: true } } })),
    send: (name: string, text: string) =>
      unwrap<SendResult>(client.POST('/v1/bots/{name}/messages', { params: at(name), body: { text } })),
    keys: (name: string, keys: string[], epoch: number) =>
      unwrap<void>(client.POST('/v1/bots/{name}/keys', { params: at(name), body: { keys, epoch } })),
    /** With colour codes: what the pane shows, or `lines` rows back from there. */
    screen: (name: string, lines?: number) =>
      unwrap<Screen>(
        client.GET('/v1/bots/{name}/screen', {
          params: { ...at(name), query: { format: 'ansi', source: lines ? 'recent' : 'visible', lines } },
        }),
      ),
    profiles: async () => (await unwrap(client.GET('/v1/profiles'))).items,

    addProfile: (profile: NewProfile) => unwrap(client.POST('/v1/profiles', { body: profile })),
    removeProfile: (name: string) => unwrap<void>(client.DELETE('/v1/profiles/{name}', { params: at(name) })),
    async transcript(name: string, limit: number, offset: number): Promise<Transcript> {
      const window = await unwrap(
        client.GET('/v1/bots/{name}/transcript', { params: { ...at(name), query: { limit, offset } } }),
      )
      return { ...window, session_id: window.session_id ?? null }
    },
    sessions: async (name: string) =>
      (await unwrap(client.GET('/v1/bots/{name}/sessions', { params: at(name) }))).items,
    teams: async () =>
      served.teams ? pending<TeamsDoc>('GET', '/v1/teams') : (readJson<TeamsDoc>(TEAMS_KEY) ?? NO_TEAMS),
    async putTeams(doc: TeamsDoc) {
      if (served.teams) return pending<TeamsDoc>('PUT', '/v1/teams', doc)
      const saved = { ...doc, rev: doc.rev + 1 }
      write(TEAMS_KEY, JSON.stringify(saved))
      return saved
    },
  }
}

export type Api = ReturnType<typeof createApi>
