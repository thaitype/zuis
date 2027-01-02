// Made-up data. No text here comes from a real session.
import type { LogEntry } from '../lib/logs'
import type { SessionInfo, Turn } from '../api/types'
import type { TeamsDoc } from '../api/types'
import type { BotInfo, BotStatus, ProfileInfo, RuntimeInfo, StatusReason } from '../api/types'

const ago = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString()

export function makeBot(name: string, status: BotStatus, reason: StatusReason, extra: Partial<BotInfo> = {}): BotInfo {
  return {
    name,
    status,
    reason,
    profile: 'claude',
    home: `~/zuis/bots/${name}`,
    provider: 'terminal',
    kind: 'claude-code',
    runtime: 'local',
    sandboxed: false,
    volume: null,
    missing: null,
    waiting_for: null,
    while_working: 'queue',
    can_steer: true,
    run_as: { uid: 1000, same_user: true, user_namespace: 'none' },
    agent: { engine: 'herdr', label: `zuis-${name}` },
    epoch: status === 'created' ? 0 : 1,
    created_at: ago(86_400),
    started_at: status === 'created' ? null : ago(3_600),
    last_active_at: status === 'created' ? null : ago(600),
    machine: 'this-machine',
    agent_session: status === 'created' ? null : `session-${name}-2`,
    ...extra,
  }
}

/** A bot of the docker runtime: sandboxed, with a volume for a home. */
export function makeDockerBot(name: string, status: BotStatus, reason: StatusReason, extra: Partial<BotInfo> = {}): BotInfo {
  const box = [...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7).toString(16).padStart(8, '0').slice(-8)
  return makeBot(name, status, reason, {
    runtime: 'docker',
    sandboxed: true,
    volume: `zuis-box-${box}`,
    home: `/home/zuis/.zuis/node/bots/${name}`,
    run_as: status === 'created' ? { uid: null, same_user: null, user_namespace: 'none' } : { uid: 1000, same_user: false, user_namespace: 'none' },
    ...extra,
  })
}

/** What `GET /v1/runtimes` says in the mock until a test changes it. */
export const runtimes = (): RuntimeInfo[] => [
  { name: 'local', available: true, sandboxed: false, run_as: { uid: 1000, same_user: true, user_namespace: 'none' } },
  { name: 'docker', available: true, sandboxed: true, run_as: { uid: 1000, same_user: false, user_namespace: 'none' } },
]

export const bots = (): BotInfo[] => [
  makeBot('planner', 'blocked', 'blocked', { last_active_at: ago(120) }),
  makeBot('reviewer-1', 'working', 'working', { last_active_at: ago(20) }),
  makeBot('docs-bot', 'idle', 'ready', { last_active_at: ago(900) }),
  makeBot('writer', 'idle', 'ready', { last_active_at: ago(3_000) }),
  makeBot('night-watch', 'unknown', 'unknown', { last_active_at: ago(5_000) }),
  makeBot('scout', 'idle', 'ready', { last_active_at: ago(4_000), kind: 'grok', profile: 'grok' }),
  makeBot('helper', 'created', 'created'),
  makeBot('old-scraper', 'stopped', 'stopped', { last_active_at: ago(90_000) }),
  makeDockerBot('sandbox-bot', 'idle', 'ready', { last_active_at: ago(1_500) }),
  // Its volume was removed outside zuis.
  makeDockerBot('lost-bot', 'stopped', 'gone', { last_active_at: ago(80_000), missing: 'volume' }),
  // A name of 31 characters, for the chat and the logs at a phone's width.
  makeBot('release-notes-and-changelog-bot', 'idle', 'ready', { last_active_at: ago(7_000) }),
]

export const profiles = (): ProfileInfo[] => [
  { name: 'claude', kind: 'claude-code', permission_mode: 'manual', while_working: 'queue', source: 'builtin', description: 'Waits at permission prompts.' },
  { name: 'grok', kind: 'grok', permission_mode: null, while_working: 'queue', source: 'builtin', description: 'Waits at permission prompts.' },
  { name: 'claude-work', kind: 'claude-code', permission_mode: 'manual', while_working: 'queue', source: 'stored', description: 'Work account.', model: 'sonnet' },
]

export const teams = (): TeamsDoc => ({
  version: 1,
  rev: 1,
  teams: [{ id: 'team-release', name: 'Release', members: ['planner', 'reviewer-1'] }],
})

const turn = (role: string, seconds: number, text: string | null, more: Partial<Turn> = {}): Turn => ({
  role,
  timestamp: ago(seconds),
  text,
  tools: [],
  ...more,
})

export function transcript(): Turn[] {
  const old = Array.from({ length: 40 }, (_, i) => [
    turn('human', 8_000 - i * 100, `Step ${i + 1}: check the sample module.`),
    turn('agent', 7_990 - i * 100, `Step ${i + 1} is checked.`),
  ]).flat()
  return [
    ...old,
    turn('human', 300, 'Review the retry change and sum it up.'),
    turn('agent', 290, null, {
      tools: [{ id: 't1', name: 'Read', input: { file_path: 'src/send.rs' }, result: 'fn send() {}', is_task: false, is_error: false }],
    }),
    turn('agent', 270, null, {
      tools: [{ id: 't2', name: 'Bash', input: { command: 'cargo test' }, result: '2 passed', is_task: false, is_error: false }],
    }),
    turn(
      'agent',
      252,
      'The change adds retries to the sender.\n\n- Tests cover the retry path.\n- The timeout is fixed:\n\n```rust\nlet timeout = Duration::from_secs(30);\n```',
    ),
    turn('event', 240, 'Background task finished'),
    turn('human', 60, 'Read the timeout from the config, please.'),
    // Messages from other bots (C10): one run, a code block, another bot, a long name and a removed bot.
    turn('human', 50, '<sender>planner</sender>\nThe plan is ready. Start with the timeout.'),
    turn('human', 49, '<sender>planner</sender>\nThe change is in `send.rs`:\n\n```rust\nlet timeout = config.timeout.unwrap_or(Duration::from_secs(30)); // read once at start, never again\n```'),
    turn('agent', 45, 'Done: the timeout comes from the config.'),
    turn('human', 40, '<sender>reviewer-1</sender>\nLooks good. One thing: log the value that was read.'),
    turn('human', 30, '<sender>release-notes-and-changelog-bot</sender>\nThe changelog has a line for this.'),
    // The widest letters at the longest name: the name is cut at a phone's width.
    turn('human', 25, `<sender>${'m'.repeat(32)}</sender>\nMy name does not fit.`),
    turn('human', 20, '<sender>retired-checker</sender>\nThis check passed before I was removed.'),
    turn('human', 10, '&lt;sender>planner</sender>\nA person typed this tag, so it stays a person\'s message.'),
  ]
}

export function grokTranscript(): Turn[] {
  return [
    turn('human', 4_200, 'List the open items in the notes.'),
    turn('agent', 4_100, null, {
      tools: [{ id: 'g1', name: 'read_file', input: { path: 'notes.md' }, result: '- tidy\n- release', is_task: false, is_error: false }],
    }),
    turn('agent', 4_000, 'Two items are open.'),
  ]
}

export function sessions(name: string, active: string | null | undefined): SessionInfo[] {
  if (!active) return []
  return [
    { id: `session-${name}-2`, name: 'Review the retry change', last_activity: ago(60) },
    { id: `session-${name}-1`, name: 'Check the sample module', last_activity: ago(90_000) },
  ].map((s) => ({ ...s, is_active: s.id === active }))
}

export const SCREEN = [
  ...Array.from({ length: 400 }, (_, i) => `test sample::case_${i + 1} ... ok`),
  '',
  '> Read the timeout from the config, please.',
  '  Edit(src/send.rs)',
  '+ let timeout = cfg.send_timeout;',
  '- let timeout = Duration::from_secs(30);',
]

export const DIALOG = [
  '> Get the release ready.',
  '  Bash(git push origin release)',
  '',
  ' Do you want to proceed?',
  ' > 1. Yes',
  '   2. No, and say what to do instead',
]

/** A send log of two days, oldest first: people, a program and bots, and some that failed. */
export function logs(now = Date.now()): LogEntry[] {
  const names = ['planner', 'writer', 'docs-bot', 'qa']
  const texts = [
    'Please run the nightly checks and tell me what failed.',
    'Draft the release notes for 0.6 from the changelog.',
    'Review the open pull request and list what is missing.',
    'ขอสรุปงานของวันนี้ให้หน่อย แล้วบอกด้วยว่ามีอะไรค้างอยู่',
    'Deploy the build to the staging bot and report back when it is up. Then check the health routes, the log size, and the version it prints, and send me all three lines in one message.',
  ]
  const out: LogEntry[] = []
  for (let i = 1; i <= 120; i++) {
    const ts = new Date(now - (121 - i) * 17 * 60_000).toISOString()
    const bot = names[i % names.length]
    const kind = i % 5
    const row: LogEntry = { id: i, ts, via: 'web-oidc', actor: 'dana', from_bot: null, bot, text: texts[i % texts.length], state: 'delivered', error: null }
    if (kind === 1 || kind === 2) {
      row.from_bot = names[(i + 1) % names.length]
      row.via = 'client-local'
      row.actor = null
    } else if (kind === 3) {
      row.via = 'client-oidc'
      row.actor = 'nightly'
    } else if (kind === 4 && i % 2) {
      row.via = 'web-password'
      row.actor = null
    }
    if (i % 29 === 0) Object.assign(row, { state: 'failed', error: 'bot_not_running' })
    if (i % 40 === 0) row.state = 'uncertain'
    out.push(row)
  }
  return out
}
