import { describe, expect, it } from 'vitest'
import type { Turn } from '@/api/types'
import { buildDisplayItems } from '@/lib/displayItems'
import { groupBotRuns, parseBotMessage } from './botMessage'

const human = (second: number, text: string): [number, Turn] => [
  second,
  { role: 'human', timestamp: new Date(Date.UTC(2026, 0, 1, 0, 0, second)).toISOString(), text, tools: [] },
]
const agent = (second: number, text: string): [number, Turn] => [second, { ...human(second, text)[1], role: 'agent' }]
const runs = (list: [number, Turn][]) => groupBotRuns(buildDisplayItems(list)).map((i) => (i.kind === 'botrun' ? `${i.bot}:${i.bubbles.length}` : i.kind))

describe('a message from a bot', () => {
  it('is the exact tag, a newline and the rest', () => {
    expect(parseBotMessage('<sender>helper-2</sender>\nhello\nthere')).toEqual({ bot: 'helper-2', body: 'hello\nthere' })
    expect(parseBotMessage('<sender>a</sender>\n')).toEqual({ bot: 'a', body: '' })
  })

  it.each([
    ['no newline', '<sender>a</sender> hello'],
    ['not at the start', ' <sender>a</sender>\nhello'],
    ['not on the first line', 'hi\n<sender>a</sender>\nhello'],
    ['a name that starts with a digit', '<sender>1a</sender>\nx'],
    ['a capital', '<sender>Helper</sender>\nx'],
    ['a name of 33 characters', `<sender>a${'b'.repeat(32)}</sender>\nx`],
    ['an empty name', '<sender></sender>\nx'],
    ['a space in the name', '<sender>a b</sender>\nx'],
    ['a carriage return before the newline', '<sender>a</sender>\r\nx'],
  ])('is not one with %s', (_, text) => {
    expect(parseBotMessage(text)).toBeNull()
  })

  it('is not one when a person typed the tag, which zuisd escapes', () => {
    expect(parseBotMessage('&lt;sender>a</sender>\nhello')).toBeNull()
  })

  it('takes a name of 32 characters', () => {
    const name = `a${'b'.repeat(31)}`
    expect(parseBotMessage(`<sender>${name}</sender>\nx`)?.bot).toBe(name)
  })
})

describe('runs of messages', () => {
  it('are the messages of one bot with nothing between them', () => {
    const list = [human(0, '<sender>a</sender>\none'), human(1, '<sender>a</sender>\ntwo'), human(2, '<sender>a</sender>\nthree')]
    expect(runs(list)).toEqual(['a:3'])
  })

  it('end when the bot changes, with no other turn between', () => {
    expect(runs([human(0, '<sender>a</sender>\none'), human(1, '<sender>b</sender>\ntwo'), human(2, '<sender>a</sender>\nthree')])).toEqual(['a:1', 'b:1', 'a:1'])
  })

  it('end at a person, at an answer and at a folded group of tools', () => {
    const tools: [number, Turn] = [3, { ...agent(3, '')[1], text: null, tools: [{ id: 't', name: 'Read', input: {}, result: null, is_task: false, is_error: false }] }]
    expect(runs([human(0, '<sender>a</sender>\none'), human(1, 'a person'), human(2, '<sender>a</sender>\ntwo'), agent(3, 'ok'), human(4, '<sender>a</sender>\nthree')])).toEqual([
      'a:1',
      'turn',
      'a:1',
      'turn',
      'a:1',
    ])
    expect(runs([human(0, '<sender>a</sender>\none'), tools, human(4, '<sender>a</sender>\nthree')])).toEqual(['a:1', 'group', 'a:1'])
  })

  it('leave a person who typed a tag among the people', () => {
    expect(runs([human(0, '&lt;sender>a</sender>\nhi')])).toEqual(['turn'])
  })
})
