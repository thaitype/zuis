import { describe, expect, it } from 'vitest'
import type { Turn } from '@/api/types'
import { buildDisplayItems, groupHeader } from './displayItems'

const at = (second: number) => new Date(Date.UTC(2026, 0, 1, 0, 0, second)).toISOString()
const tool = (name: string) => ({ id: name, name, input: {}, result: null, is_task: false, is_error: false })
const turn = (second: number, text: string | null, ...tools: string[]): [number, Turn] => [
  second,
  { role: 'agent', timestamp: at(second), text, tools: tools.map(tool) },
]

describe('tool calls with no text between them', () => {
  it('are one line that says what ran and for how long', () => {
    const items = buildDisplayItems([turn(0, null, 'Read'), turn(10, null, 'Bash'), turn(75, 'done')])
    expect(items.map((i) => i.kind)).toEqual(['group', 'turn'])
    const [first] = items
    expect(first.kind === 'group' && groupHeader(first.group, false)).toBe('Worked for 1m 15s · 2 tools · Read, Bash')
  })

  it('say that they are running while nothing has followed', () => {
    const [last] = buildDisplayItems([turn(0, null, 'Read')])
    expect(last.kind === 'group' && groupHeader(last.group, true)).toBe('Working…')
    expect(last.kind === 'group' && groupHeader(last.group, false)).toBe('Read')
  })
})
