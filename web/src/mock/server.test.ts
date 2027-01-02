// The queue of the mock server, which the tests of the page stand on.
import { afterEach, describe, expect, it, vi } from 'vitest'
import * as fixtures from './fixtures'
import { createMock, type MockOptions } from './server'

afterEach(() => {
  vi.useRealTimers()
})

function server(options: MockOptions = {}) {
  const mock = createMock({ delay: 0, logs: [], bots: [fixtures.makeBot('claude-1', 'idle', 'ready')], ...options })
  const ask = async (method: string, path: string, body?: unknown) => {
    const answer = await mock.fetch(new Request(`http://zuis.test/v1${path}`, { method, body: body ? JSON.stringify(body) : undefined }))
    const text = await answer.text()
    return { status: answer.status, body: text ? JSON.parse(text) : null }
  }
  const bot = mock.bot('claude-1')
  const become = (status: typeof bot.status, reason: typeof bot.reason) => Object.assign(bot, { status, reason })
  const send = (text: string) => ask('POST', '/bots/claude-1/messages', { text })
  const queue = async () => (await ask('GET', '/bots/claude-1/queue')).body
  const texts = async () => (await queue()).messages.map((m: { text: string }) => m.text)
  const log = async () => (await ask('GET', '/logs')).body.entries.map((e: { text: string; state: string; error: string | null }) => [e.text, e.state, e.error])
  const waiting = async () => ((await ask('GET', '/bots/claude-1')).body as { waiting?: number }).waiting
  return { mock, ask, bot, become, send, queue, texts, log, waiting }
}

/** A working bot with three messages waiting. */
async function busy(options: MockOptions = {}) {
  const s = server(options)
  s.become('working', 'working')
  const ids: number[] = []
  for (const text of ['one', 'two', 'three']) ids.push((await s.send(text)).body.queue_id)
  return { ...s, ids }
}

describe('a send', () => {
  it('to a ready bot is typed at once', async () => {
    const s = server({ delay: 60_000 })
    s.become('idle', 'ready')
    expect((await s.send('go')).body.outcome).toBe('delivered')
    expect(await s.texts()).toEqual([])
    expect(await s.log()).toEqual([['go', 'delivered', null]])
  })

  it('to a busy or blocked bot waits, and says its place', async () => {
    const s = server()
    s.become('working', 'working')
    expect((await s.send('one')).body).toMatchObject({ outcome: 'queued', position: 1, mode: 'queue', reason: 'working' })
    s.become('blocked', 'blocked')
    expect((await s.send('two')).body).toMatchObject({ outcome: 'queued', position: 2 })
    expect(await s.texts()).toEqual(['one', 'two'])
    expect(await s.waiting()).toBe(2)
    expect(await s.log()).toEqual([])
  })

  it('never passes what waits', async () => {
    const s = await busy({ delay: 60_000 })
    s.become('idle', 'ready')
    expect((await s.send('four')).body).toMatchObject({ outcome: 'queued' })
    expect(await s.texts()).toEqual(['one', 'two', 'three', 'four'])
  })

  it('to a stopped bot is refused', async () => {
    const s = server()
    s.become('stopped', 'stopped')
    expect((await s.send('go')).body.error.code).toBe('bot_not_running')
  })
})

describe('the queue', () => {
  it('is typed one message a turn, the one being typed without a place and not counted', async () => {
    vi.useFakeTimers()
    const s = await busy({ delay: 1000 })
    s.mock.becomeReady('claude-1')
    let { messages } = await s.queue()
    expect(messages.map((m: { state: string; position: number | null }) => [m.state, m.position])).toEqual([
      ['sending', null],
      ['waiting', 1],
      ['waiting', 2],
    ])
    expect(await s.waiting()).toBe(2)
    await vi.advanceTimersByTimeAsync(1000)
    expect(s.bot.status).toBe('working')
    expect(await s.texts()).toEqual(['two', 'three'])
    expect(await s.log()).toEqual([['one', 'delivered', null]])
    // The turn ends, and the next one goes.
    await vi.advanceTimersByTimeAsync(1000)
    messages = (await s.queue()).messages
    expect(messages[0]).toMatchObject({ text: 'two', state: 'sending' })
  })

  it('keeps who sent a message, into the log', async () => {
    const s = server()
    s.become('working', 'working')
    s.mock.addQueued('claude-1', { text: 'from a bot', from_bot: 'planner', via: 'client-local' })
    s.mock.becomeReady('claude-1')
    const [row] = (await s.ask('GET', '/logs')).body.entries
    expect(row).toMatchObject({ text: 'from a bot', from_bot: 'planner', via: 'client-local' })
  })

  it('deletes one or all that wait, never the one being typed', async () => {
    const s = await busy({ delay: 60_000 })
    s.mock.becomeReady('claude-1')
    const gone = await s.ask('DELETE', `/bots/claude-1/queue/${s.ids[0]}`)
    expect([gone.status, gone.body.error.code]).toEqual([409, 'queue_item_gone'])
    expect((await s.ask('DELETE', `/bots/claude-1/queue/${s.ids[1]}`)).status).toBe(204)
    expect(await s.texts()).toEqual(['one', 'three'])
    expect((await s.ask('DELETE', `/bots/claude-1/queue/${s.ids[1]}`)).body.error.code).toBe('queue_item_gone')
    expect((await s.ask('DELETE', '/bots/claude-1/queue')).status).toBe(204)
    expect(await s.texts()).toEqual(['one'])
    expect(await s.waiting()).toBe(0)
    expect(await s.log()).toEqual([
      ['two', 'cancelled', 'deleted'],
      ['three', 'cancelled', 'deleted'],
    ])
  })

  it('moves a message before another, or to the end', async () => {
    const s = await busy()
    const [one, two, three] = s.ids
    const move = async (id: number, before: number | null) => (await s.ask('POST', `/bots/claude-1/queue/${id}/move`, { before })).body
    expect((await move(three, one)).messages.map((m: { text: string }) => m.text)).toEqual(['three', 'one', 'two'])
    await move(three, null)
    expect(await s.texts()).toEqual(['one', 'two', 'three'])
    await move(two, two)
    expect(await s.texts()).toEqual(['one', 'two', 'three'])
    expect((await move(one, 999)).error.code).toBe('queue_item_gone')
    expect((await move(999, one)).error.code).toBe('queue_item_gone')
  })

  it('is cancelled by a stop, which says how many, and by a remove', async () => {
    const s = await busy()
    expect((await s.ask('POST', '/bots/claude-1/stop')).body.cancelled).toBe(3)
    expect(await s.texts()).toEqual([])
    expect(await s.waiting()).toBe(0)
    expect((await s.log())[0]).toEqual(['one', 'cancelled', 'bot_stopped'])
    const other = await busy()
    await other.ask('DELETE', '/bots/claude-1')
    expect((await other.log()).map((r: unknown[]) => r[2])).toEqual(['bot_removed', 'bot_removed', 'bot_removed'])
  })

  it('goes on after an interrupt, which a blocked or unknown bot refuses', async () => {
    const s = await busy({ delay: 60_000 })
    for (const [status, code] of [['blocked', 'bot_blocked'], ['unknown', 'bot_not_ready']] as const) {
      s.become(status, status)
      expect((await s.ask('POST', '/bots/claude-1/interrupt')).body.error.code).toBe(code)
    }
    s.become('working', 'working')
    await s.ask('POST', '/bots/claude-1/interrupt')
    expect((await s.queue()).messages[0]).toMatchObject({ text: 'one', state: 'sending' })
  })
})
