// zuisd in memory, behind the `fetch` the client is given. It follows the API
// contract closely enough to drive every screen.
import type { QueueMessage, Turn } from '../api/types'
import type { TeamsDoc } from '../api/types'
import type { BotInfo, BotStatus, NewProfile, NodeSettings, ProfileEdit, RuntimeInfo, StatusReason, ProfileInfo } from '../api/types'
import type { LogEntry, QueuedEntry } from '../lib/logs'
import * as fixtures from './fixtures'

const PAGE = 50
const NAME = /^[a-z][a-z0-9-]{0,31}$/

/** What a create or an edit writes: an edit replaces, so what is left out is emptied. */
function written(kind: string, body: ProfileEdit) {
  return {
    description: body.description ?? null,
    model: body.model ?? null,
    permission_mode: body.permission_mode ?? (kind === 'claude-code' ? 'manual' : null),
    while_working: body.while_working === 'steer' ? ('steer' as const) : ('queue' as const),
  }
}

/** Answered with 201. */
class Made {
  readonly value: unknown
  constructor(value: unknown) {
    this.value = value
  }
}

class Refused {
  readonly status: number
  readonly code: string
  readonly message: string
  constructor(status: number, code: string, message = code) {
    this.status = status
    this.code = code
    this.message = message
  }
}

/** With this, the mock wants a sign-in, as zuisd does with auth on. */
export interface MockAuth {
  /** The password there is; none means the setup code is wanted first. */
  password?: string
  /** The setup code. */
  code?: string
  /** Sign-in through an identity provider is on. */
  oidc?: boolean
  /** `false`: no password, as with ZUIS_AUTH_LOCAL=false. */
  local?: boolean
  /** The name that the provider gave (`sub`): the session is one of sign-in through it. */
  sub?: string
  /** Already signed in (as by the provider), with or without a password. */
  signedIn?: boolean
}

export interface MockOptions {
  /** Milliseconds a start or a reply takes. */
  delay?: number
  bots?: BotInfo[]
  auth?: MockAuth
  /** The send log, oldest first. Without it the log is made up. */
  logs?: LogEntry[]
  /** The profiles. Without it, those of the fixtures. */
  profiles?: ProfileInfo[]
  /** Where bots can run. Without it, local and an available docker. */
  runtimes?: RuntimeInfo[]
}

/** A message the mock holds until its bot is ready. Its place is told when asked. */
type Held = Omit<QueueMessage, 'position'>

/** What a session of the mock sends back, and wants with each write. */
export const MOCK_CSRF = 'mock-csrf-value'

export function createMock({ delay = 3_000, bots = fixtures.bots(), auth, logs: seeded, runtimes: seededRuntimes, profiles: seededProfiles }: MockOptions = {}) {
  let password = auth?.password
  let signedIn = auth?.signedIn ?? false
  const byName = new Map(bots.map((bot) => [bot.name, bot]))
  const turns = new Map<string, Turn[]>()
  const sizes = new Map<string, { cols: number; rows: number }>()
  const profiles = seededProfiles ?? fixtures.profiles()
  let settings: NodeSettings = { auto_trust: false }
  const queues = new Map<string, Held[]>()
  let queued = 0
  let teams = fixtures.teams()
  /** Every request, for tests. */
  const calls: string[] = []
  let ledger: LogEntry[] = seeded ?? fixtures.logs()
  let epoch = 'epoch-1'
  let runtimes = seededRuntimes ?? fixtures.runtimes()
  /** While set, a read of the runtimes is refused with this status. */
  let runtimesDown: number | null = null
  /** While set, every read of the log is refused with this status. */
  let logsDown: number | null = null
  /** While set, a read of the log waits for it. */
  let logsHold: Promise<void> | null = null
  const record = (bot: string, text: string, state = 'delivered', error: string | null = null, from: Partial<Pick<LogEntry, 'via' | 'actor' | 'from_bot' | 'mode' | 'queued_at'>> & { id?: number } = {}) => {
    const { via = 'web-password', actor = null, from_bot = null, mode = 'queue', queued_at = null, id: queue_id = null } = from
    ledger.push({ id: (ledger.at(-1)?.id ?? 0) + 1, ts: new Date().toISOString(), via, actor, from_bot, bot, text, state, error, mode, queue_id, queued_at })
  }

  const find = (name: string) => {
    const bot = byName.get(name)
    if (!bot) throw new Refused(404, 'bot_not_found', `There is no bot named ${name}.`)
    return bot
  }
  const set = (bot: BotInfo, status: BotStatus, reason: StatusReason, waitingFor = 'permission') => {
    bot.status = status
    bot.reason = reason
    bot.waiting_for = status === 'blocked' ? waitingFor : null
    bot.last_active_at = new Date().toISOString()
    if (reason === 'ready') deliver(bot)
  }
  const later = (run: () => void) => (delay === 0 ? run() : void setTimeout(run, delay))
  const history = (name: string) => {
    let list = turns.get(name)
    if (!list) {
      const bot = byName.get(name)
      list = !bot?.agent_session ? [] : bot.kind === 'grok' ? fixtures.grokTranscript() : fixtures.transcript()
      turns.set(name, list)
    }
    return list
  }

  const held = (name: string) => queues.get(name) ?? []
  /** Keeps a queue, and on its bot the number that waits: the one being typed is not among them. */
  const keep = (bot: BotInfo, queue: Held[]) => {
    queues.set(bot.name, queue)
    bot.waiting = queue.filter((m) => m.state === 'waiting').length
  }
  const asked = (queue: Held[]) => {
    let position = 0
    return queue.map((m) => ({ ...m, position: m.state === 'waiting' ? ++position : null }))
  }
  const queueOf = (bot: BotInfo) => ({ bot: bot.name, messages: asked(held(bot.name)), reason: bot.reason, waiting_for: bot.waiting_for })

  function add(bot: BotInfo, message: Partial<Held> & { text: string }) {
    const full: Held = { id: ++queued, via: 'web-password', actor: null, from_bot: null, mode: 'queue', state: 'waiting', queued_at: new Date().toISOString(), ...message }
    keep(bot, [...held(bot.name), full])
    return full
  }

  /** The agent gets a message, and works on it for a while. */
  function type(bot: BotInfo, text: string, from: Partial<Pick<LogEntry, 'via' | 'actor' | 'from_bot'>> = {}) {
    record(bot.name, text, 'delivered', null, from)
    const list = history(bot.name)
    list.push({ role: 'human', timestamp: new Date().toISOString(), text, tools: [] })
    const run = bot.epoch
    set(bot, 'working', 'working')
    later(() => {
      // A turn that was stopped, or a run that ended, has no reply.
      if (bot.epoch !== run || bot.status !== 'working') return
      list.push({ role: 'agent', timestamp: new Date().toISOString(), text: 'Done (a made-up reply).', tools: [] })
      set(bot, 'idle', 'ready')
    })
  }

  /** Types the first that waits: it is `sending` until the agent has it. */
  function deliver(bot: BotInfo) {
    const [head] = held(bot.name)
    if (!head || head.state === 'sending') return
    head.state = 'sending'
    keep(bot, held(bot.name))
    later(() => {
      if (!held(bot.name).includes(head)) return
      keep(bot, held(bot.name).filter((m) => m !== head))
      type(bot, head.text, head)
    })
  }

  /** Takes what waits out of the queue, into the send log. */
  function cancel(bot: BotInfo, why: string, which: (m: Held) => boolean = () => true) {
    const gone = held(bot.name).filter((m) => m.state === 'waiting' && which(m))
    for (const m of gone) record(bot.name, m.text, 'cancelled', why, m)
    keep(bot, held(bot.name).filter((m) => !gone.includes(m)))
    return gone.length
  }

  /** The waiting message with this id: one being typed, or gone, is refused. */
  function waiting(bot: BotInfo, id: unknown) {
    const found = held(bot.name).find((m) => m.id === Number(id) && m.state === 'waiting')
    if (!found) throw new Refused(409, 'queue_item_gone', 'The message is being typed, or has left the queue.')
    return found
  }

  /** `/v1/bots/{name}/queue`, as @ref SERVER-11 says it. */
  function queueRoute(method: string, bot: BotInfo, id: string | undefined, move: string | undefined, body: unknown): unknown {
    if (id === undefined && method === 'GET') return queueOf(bot)
    if (id === undefined && method === 'DELETE') {
      cancel(bot, 'deleted')
      return undefined
    }
    if (method === 'DELETE' && !move) {
      const message = waiting(bot, id)
      cancel(bot, 'deleted', (m) => m === message)
      return undefined
    }
    if (method === 'POST' && move === 'move') {
      const message = waiting(bot, id)
      const { before = null } = body as { before?: number | null }
      const target = before === null ? null : waiting(bot, before)
      if (target !== message) {
        const rest = held(bot.name).filter((m) => m !== message)
        rest.splice(target ? rest.indexOf(target) : rest.length, 0, message)
        keep(bot, rest)
      }
      return queueOf(bot)
    }
    throw new Refused(404, 'invalid_request', 'No such route.')
  }

  /** A change of the document raises its revision. */
  const removeFromTeams = (doc: TeamsDoc, name: string): TeamsDoc =>
    doc.teams.some((t) => t.members.includes(name))
      ? { ...doc, rev: doc.rev + 1, teams: doc.teams.map((t) => ({ ...t, members: t.members.filter((m) => m !== name) })) }
      : doc

  function botRoute(method: string, name: string, action: string, query: URLSearchParams, body: unknown): unknown {
    const bot = find(name)
    const running = bot.status !== 'created' && bot.status !== 'stopped'
    switch (`${method} ${action}`) {
      case 'GET ':
        return bot
      case 'DELETE ':
        cancel(bot, 'bot_removed')
        queues.delete(name)
        byName.delete(name)
        turns.delete(name)
        if (bot.runtime === 'docker') {
          // As zuisd: the container goes, the volume stays, unless it was gone already.
          teams = removeFromTeams(teams, name)
          return {
            detail: `its volume ${bot.volume} is kept`,
            volume: { name: bot.volume, kept: bot.missing !== 'volume' },
          }
        }
        // As zuisd: a change of the document raises its revision.
        teams = removeFromTeams(teams, name)
        return undefined
      case 'POST start': {
        if (running) throw new Refused(409, 'bot_running', 'The bot is already running.')
        if (bot.runtime === 'docker') {
          if (bot.reason === 'gone') throw new Refused(409, 'runtime_gone', `Its ${bot.missing ?? 'container'} was removed outside zuis.`)
          const docker = runtimes.find((r) => r.name === 'docker')
          if (!docker?.available) throw new Refused(503, 'runtime_unavailable', docker?.reason ?? 'Docker does not answer')
          // The user of the image is known once it has been started.
          bot.run_as = { uid: 1000, same_user: false, user_namespace: 'none' }
        }
        const start = body as { continue?: boolean; session?: string }
        if (start.continue && !bot.agent_session) throw new Refused(409, 'no_session', 'There is no session to continue.')
        const fresh = bot.epoch === 0
        bot.epoch += 1
        bot.agent_session = start.session ?? (start.continue ? bot.agent_session : `session-${name}-${bot.epoch}`)
        if (!start.continue && !start.session) turns.set(name, [])
        set(bot, 'unknown', 'unknown')
        // A new home asks to be trusted.
        later(() => (fresh ? set(bot, 'blocked', 'blocked', 'trust') : set(bot, 'idle', 'ready')))
        return bot
      }
      case 'POST stop': {
        const cancelled = cancel(bot, 'bot_stopped')
        keep(bot, [])
        set(bot, 'stopped', 'stopped')
        return cancelled ? { ...bot, cancelled } : bot
      }
      case 'POST messages': {
        const { text, mode: asked_for } = body as { text: string; mode?: string }
        if (!running) throw new Refused(409, 'bot_not_running')
        let mode = asked_for ?? bot.while_working ?? 'queue'
        const sent = () => ({ bot: name, at: new Date().toISOString(), mode, bytes: text.length, removed_chars: 0 })
        // Into the turn that runs, ahead of what waits.
        if (mode === 'steer' && bot.status === 'working' && bot.can_steer !== false) {
          record(name, text, 'delivered')
          history(name).push({ role: 'human', timestamp: new Date().toISOString(), text, tools: [] })
          return { ...sent(), outcome: 'delivered' }
        }
        // Send now ends the turn; at a card or an unknown state it presses no key.
        if (mode === 'now' && (bot.status === 'working' || bot.status === 'idle')) {
          type(bot, text)
          return { ...sent(), outcome: 'delivered' }
        }
        // What cannot be steered waits like any other, and the answer says so.
        if (mode === 'steer') mode = 'queue'
        if (bot.status === 'idle' && !held(name).length) {
          type(bot, text)
          return { ...sent(), outcome: 'delivered' }
        }
        // A busy or blocked bot is no refusal: the message waits.
        const message = add(bot, { text, mode })
        // Send now waits at the head, behind earlier ones of its kind.
        if (mode === 'now') {
          const list = held(name).filter((m) => m !== message)
          const at = list.findIndex((m) => m.state === 'waiting' && m.mode !== 'now')
          list.splice(at < 0 ? list.length : at, 0, message)
          keep(bot, list)
        }
        const place = asked(held(name)).find((m) => m.id === message.id)!.position
        const answer = { ...sent(), outcome: 'queued', queue_id: message.id, position: place, reason: bot.reason, waiting_for: bot.waiting_for }
        if (bot.status === 'idle') deliver(bot)
        return answer
      }
      case 'POST keys': {
        const { keys, epoch } = body as { keys: string[]; epoch?: number }
        if (!running) throw new Refused(409, 'bot_not_running')
        if (epoch !== undefined && epoch !== bot.epoch) throw new Refused(409, 'stale_epoch')
        if (bot.status === 'blocked' && keys.includes('Enter')) set(bot, 'idle', 'ready')
        if (bot.status === 'working' && keys.includes('Escape')) set(bot, 'idle', 'ready')
        return undefined
      }
      case 'POST interrupt': {
        if (!running) throw new Refused(409, 'bot_not_running')
        // No key is pressed into a question.
        if (bot.status === 'blocked') throw new Refused(409, 'bot_blocked', `${name}: no key was pressed, the bot is at a question`)
        if (bot.status === 'unknown') throw new Refused(409, 'bot_not_ready')
        if (bot.status === 'working') set(bot, 'idle', 'ready')
        return undefined
      }
      case 'POST resize': {
        if (!running) throw new Refused(409, 'bot_not_running')
        sizes.set(name, body as { cols: number; rows: number })
        return null
      }
      case 'GET screen': {
        if (!running) throw new Refused(409, 'bot_not_running')
        // A pane of 120 by 40.
        const lines = query.get('source') === 'visible' ? 40 : Number(query.get('lines') ?? 80)
        const all = bot.status === 'blocked' ? fixtures.DIALOG : fixtures.SCREEN
        return { bot: name, at: new Date().toISOString(), epoch: bot.epoch, text: all.slice(-lines).join('\r\n'), ...(sizes.get(name) ?? { cols: 120, rows: 40 }) }
      }
      case 'GET transcript': {
        const list = history(name)
        const limit = Number(query.get('limit') ?? 60)
        const end = Math.max(0, list.length - Number(query.get('offset') ?? 0))
        return { session_id: bot.agent_session ?? null, total: list.length, turns: list.slice(Math.max(0, end - limit), end) }
      }
      case 'GET sessions':
        return { items: fixtures.sessions(name, bot.agent_session) }
    }
    throw new Refused(404, 'invalid_request', 'No such route.')
  }

  /** `GET /v1/logs`, as @ref SERVER-6 says it. */
  function logsRoute(q: URLSearchParams): unknown {
    if (logsDown) throw new Refused(logsDown, 'internal', 'The log could not be read.')
    if (q.get('after') !== null && q.get('before') !== null) throw new Refused(400, 'invalid_request', 'after and before do not go together.')
    const held = q.get('epoch')
    if (held && held !== epoch) throw new Refused(409, 'logs_reset', 'The send log was reset.')
    const limit = Math.min(1000, Math.max(1, Number(q.get('limit') ?? 50)))
    const kinds = q.get('sender')?.split(',')
    const kind = (e: LogEntry) => (e.from_bot ? 'bot' : e.via.startsWith('client-') ? 'program' : 'person')
    const text = q.get('q')?.toLowerCase()
    const matches = (e: LogEntry) =>
      (!q.get('bot') || e.bot === q.get('bot')) &&
      (!q.get('from_bot') || e.from_bot === q.get('from_bot')) &&
      (!q.get('state') || e.state === q.get('state')) &&
      (!kinds || kinds.includes(kind(e))) &&
      (!text || e.text.toLowerCase().includes(text))
    const matching = ledger.filter(matches)
    // What waits for any bot, the oldest first, filtered as the rows are.
    const queued: QueuedEntry[] = [...queues.entries()]
      .flatMap(([name, queue]) => asked(queue).map((m) => ({ ...m, bot: name })))
      .sort((a, b) => a.id - b.id)
      .filter((m) => matches({ ...m, ts: m.queued_at, state: 'queued' }))
      .slice(0, limit)
      .map(({ id, bot, via, actor, from_bot, text, mode, queued_at, position }) => {
        const { reason, waiting_for } = find(bot)
        return { queue_id: id, bot, via, actor, from_bot, text, mode, queued_at, position, reason: reason as QueuedEntry['reason'], waiting_for }
      })
    const newest = ledger.at(-1)?.id ?? 0
    const after = q.get('after')
    if (after !== null) {
      const rest = matching.filter((e) => e.id > Number(after))
      const entries = rest.slice(0, limit)
      return { epoch, entries, queued, has_more: rest.length > entries.length, next: String(entries.length ? entries.at(-1)!.id : Math.max(Number(after), newest)) }
    }
    const before = q.get('before') ?? 'latest'
    const older = before === 'latest' ? matching : matching.filter((e) => e.id < Number(before))
    const entries = older.slice(-limit)
    const next = before === 'latest' ? newest : entries.length ? entries.at(-1)!.id : Number(before) - 1
    return { epoch, entries, queued, has_more: older.length > entries.length, next: String(before === 'latest' ? newest : next) }
  }

  function authRoute(method: string, action: string, body: unknown): unknown {
    const session = { via: auth?.sub ? 'web-oidc' : 'web-password', actor: auth?.sub ?? null, csrf: MOCK_CSRF, password_set: password !== undefined }
    switch (`${method} ${action}`) {
      case 'GET session':
        if (!auth) return { via: 'none', actor: null, csrf: null, password_set: null }
        if (signedIn) return session
        throw password === undefined && auth.local !== false
          ? new Refused(401, 'setup_needed', 'No password is set: use the setup code.')
          : new Refused(401, 'unauthenticated', 'No valid credential.')
      case 'POST login': {
        if (password === undefined) throw new Refused(401, 'setup_needed', 'No password is set: use the setup code.')
        if ((body as { password: string }).password !== password) throw new Refused(401, 'unauthenticated', 'The password is wrong.')
        signedIn = true
        return session
      }
      case 'POST setup': {
        const { code, password: wanted } = body as { code: string; password: string }
        if (code !== auth?.code) throw new Refused(400, 'setup_code_invalid', 'This is not the setup code.')
        if (wanted.length < 12) throw new Refused(400, 'invalid_request', 'The password is at least 12 characters.')
        password = wanted
        signedIn = true
        return session
      }
      case 'POST password': {
        const { current, new: wanted } = body as { current?: string; new: string }
        if (wanted.length < 12) throw new Refused(400, 'invalid_request', 'The password is at least 12 characters.')
        if (password !== undefined) {
          if (current === undefined) throw new Refused(400, 'invalid_request', 'The current password is needed.')
          if (current !== password) throw new Refused(400, 'invalid_request', 'The current password is wrong.')
        }
        password = wanted
        return undefined
      }
      case 'POST logout':
        signedIn = false
        return undefined
    }
    throw new Refused(404, 'invalid_request', 'No such route.')
  }

  function route(method: string, url: URL, body: unknown, csrf: string | null): unknown {
    const parts = url.pathname.split('/').slice(2).map(decodeURIComponent)
    const [root, name, action = '', id, move] = parts
    if (root === 'auth' && name === 'status') {
      const ways = auth ? [...(auth.local === false ? [] : ['token', 'password']), ...(auth.oidc ? ['oidc'] : [])] : []
      return { auth: !!auth, ways, token_url: null, oidc: null }
    }
    const open = (root === 'auth' && (name === 'login' || name === 'setup')) || (root === 'health' && name === undefined)
    if (auth && !open && !(root === 'auth' && name === 'session') && !signedIn) {
      throw password === undefined
        ? new Refused(401, 'setup_needed', 'No password is set: use the setup code.')
        : new Refused(401, 'unauthenticated', 'No valid credential.')
    }
    // A write with a session needs the value that the session gave.
    if (auth && !open && method !== 'GET' && csrf !== MOCK_CSRF) throw new Refused(403, 'csrf_failed', 'Send X-Zuis-CSRF.')
    if (root === 'auth') return authRoute(method, name, body)
    if (root === 'health' && name === undefined) return { status: 'ok' }
    if (root === 'health') {
      return { version: '0.2.0', engines: [{ kind: 'herdr', available: true, engine_version: '0.9.5' }] }
    }
    if (root === 'logs' && method === 'GET') return logsRoute(url.searchParams)
    if (root === 'runtimes' && method === 'GET') {
      if (runtimesDown !== null) throw new Refused(runtimesDown, 'internal', 'zuisd could not answer.')
      return { items: runtimes }
    }
    if (root === 'bots' && name !== undefined && action === 'queue') return queueRoute(method, find(name), id, move, body)
    if (root === 'bots' && name !== undefined) return botRoute(method, name, action, url.searchParams, body)
    if (root === 'bots' && method === 'GET') {
      const after = url.searchParams.get('after')
      const all = [...byName.values()]
        .filter((bot) => !after || bot.name > after)
        .sort((a, b) => (a.name < b.name ? -1 : 1))
      return { items: all.slice(0, PAGE), next: all.length > PAGE ? all[PAGE - 1].name : null }
    }
    if (root === 'bots' && method === 'POST') {
      const { name: wanted, profile, runtime = 'local' } = body as { name: string; profile: string; runtime?: string }
      if (!NAME.test(wanted)) throw new Refused(400, 'invalid_request', 'A name is a letter, then letters, digits or hyphens.')
      if (byName.has(wanted)) throw new Refused(409, 'bot_exists', `There is already a bot named ${wanted}.`)
      const from = profiles.find((p) => p.name === profile)
      if (!from) throw new Refused(400, 'profile_unknown')
      if (runtime !== 'local' && runtime !== 'docker') throw new Refused(400, 'invalid_request', `There is no runtime ${runtime}.`)
      const place = runtimes.find((r) => r.name === runtime)
      if (!place?.available) throw new Refused(503, 'runtime_unavailable', place?.reason ?? 'Docker does not answer')
      const make = runtime === 'docker' ? fixtures.makeDockerBot : fixtures.makeBot
      const bot = make(wanted, 'created', 'created', { profile, kind: from.kind, while_working: from.while_working, created_at: new Date().toISOString() })
      byName.set(wanted, bot)
      return bot
    }
    if (root === 'settings') {
      if (method === 'PUT') settings = { auto_trust: (body as NodeSettings).auto_trust }
      return settings
    }
    if (root === 'profiles') {
      if (method === 'GET') return { items: profiles }
      if (method === 'POST') {
        const added = body as NewProfile
        if (profiles.some((p) => p.name === added.name)) throw new Refused(409, 'profile_exists')
        if (!['claude-code', 'grok'].includes(added.kind)) throw new Refused(422, 'profile_unknown_kind')
        if (!added.command === !added.copy_command_from) throw new Refused(400, 'invalid_request', 'Give command or copy_command_from.')
        const source = profiles.find((p) => p.name === added.copy_command_from)
        if (added.copy_command_from && source?.kind !== added.kind) throw new Refused(400, 'invalid_request', 'The command does not fit.')
        // The command is kept by zuisd and never sent back.
        const info: ProfileInfo = { name: added.name, kind: added.kind, source: 'stored', ...written(added.kind, added) }
        profiles.push(info)
        return new Made(info)
      }
      const index = profiles.findIndex((p) => p.name === name)
      if (method === 'PUT' && index >= 0 && profiles[index].source !== 'stored') throw new Refused(409, 'profile_read_only')
      if (index < 0) throw new Refused(404, 'profile_not_found')
      const users = [...byName.values()].filter((bot) => bot.profile === name).map((bot) => bot.name).sort()
      if (method === 'PUT') {
        const edit = body as ProfileEdit
        profiles[index] = { ...profiles[index], ...written(profiles[index].kind, edit) }
        return { profile: profiles[index], bots: users }
      }
      if (profiles[index].source !== 'stored') throw new Refused(409, 'profile_read_only')
      if (users.length) throw new Refused(409, 'profile_in_use')
      profiles.splice(index, 1)
      return undefined
    }
    if (root === 'teams') {
      if (method === 'GET') return teams
      const next = body as TeamsDoc
      if (next.rev !== teams.rev) throw new Refused(409, 'stale_rev', 'The teams changed. Open them again.')
      teams = { ...next, rev: next.rev + 1 }
      return teams
    }
    throw new Refused(404, 'invalid_request', 'No such route.')
  }

  async function fetch(request: Request): Promise<Response> {
    const url = new URL(request.url)
    calls.push(`${request.method} ${url.pathname}${url.search}`)
    const text = await request.text()
    if (logsHold && url.pathname === '/v1/logs') await logsHold
    const json = (status: number, value: unknown) =>
      new Response(JSON.stringify(value), { status, headers: { 'Content-Type': 'application/json' } })
    try {
      const value = route(request.method, url, text ? JSON.parse(text) : {}, request.headers.get('X-Zuis-CSRF'))
      // A copy, so that what a caller holds does not change under it.
      if (value instanceof Made) return json(201, value.value)
      return value === undefined ? new Response(null, { status: 204 }) : json(200, value)
    } catch (error) {
      if (!(error instanceof Refused)) throw error
      return json(error.status, { error: { code: error.code, message: error.message, retry_safe: false } })
    }
  }

  return {
    fetch,
    calls,
    bot: find,
    /** A message that waits, as one from a bot or a program would. Nothing is typed. */
    addQueued: (name: string, message: Partial<Held> & { text: string }) => add(find(name), message).id,
    /** The agent of a bot is ready: the first that waits is typed. */
    becomeReady: (name: string) => set(find(name), 'idle', 'ready'),
    /** A message into the send log, as one sent by a bot or a program would be. */
    addLog: (entry: Partial<LogEntry> & { bot: string; text: string }) => {
      const id = (ledger.at(-1)?.id ?? 0) + 1
      ledger.push({ id, ts: new Date().toISOString(), via: 'web-password', actor: null, from_bot: null, state: 'delivered', error: null, ...entry })
      return id
    },
    /** The log is reset: another epoch, and the rows given. */
    resetLogs: (rows: LogEntry[] = []) => {
      ledger = rows
      epoch = `epoch-${Number(epoch.slice(6)) + 1}`
    },
    /** Reads of the log wait until the function that this gives is called. */
    holdLogs: () => {
      let release = () => {}
      logsHold = new Promise<void>((ok) => (release = ok))
      return () => {
        logsHold = null
        release()
      }
    },
    /** Reads of the log fail with this status; `null` lets them through. */
    failLogs: (status: number | null) => {
      logsDown = status
    },
    /** Changes where bots can run, as when Docker stops answering. */
    setRuntimes: (next: RuntimeInfo[]) => {
      runtimes = next
    },
    /** Reads of the runtimes fail with this status; `null` lets them through. */
    failRuntimes: (status: number | null) => {
      runtimesDown = status
    },
    /** The session ends, as it does after 12 hours idle. */
    expire: () => {
      signedIn = false
    },
  }
}
