import { describe, expect, it } from 'vitest'
import { makeBot } from '@/mock/fixtures'
import { sortBots } from './botList'
import { buildItems } from './teams'

const at = (name: string, when: string | null, status = 'idle') =>
  makeBot(name, status, 'ready', { last_active_at: when })

const bots = [
  at('b-old', '2026-01-01T00:00:00Z'),
  at('never-b', null),
  at('a-new', '2026-03-01T00:00:00Z'),
  at('never-a', null),
  at('stuck', '2025-01-01T00:00:00Z', 'blocked'),
]

describe('the bot list', () => {
  it('puts blocked first, then the newest, then those never active by name', () => {
    expect(sortBots(bots).map((b) => b.name)).toEqual(['stuck', 'a-new', 'b-old', 'never-a', 'never-b'])
  })

  it('finds by part of the name', () => {
    expect(sortBots(bots, 'NEW').map((b) => b.name)).toEqual(['a-new'])
  })

  it('places a team by its newest member and gives a bot to one team only', () => {
    const doc = {
      version: 1,
      rev: 1,
      teams: [
        { id: '1', name: 'one', members: ['b-old', 'gone'] },
        { id: '2', name: 'two', members: ['b-old', 'a-new'] },
      ],
    }
    const items = buildItems(bots, doc, '', new Set(['1']))
    const shape = items.map((i) => (i.kind === 'team' ? `${i.team.name}:${i.bots.map((b) => b.name)}:${i.open}` : i.bot.name))
    expect(shape).toEqual(['two:a-new:true', 'one:b-old:false', 'stuck', 'never-a', 'never-b'])
  })
})
