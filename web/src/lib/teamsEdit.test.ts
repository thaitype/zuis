import { describe, expect, it } from 'vitest'
import type { TeamsDoc } from '@/api/types'
import { countChanges, moveBot, removeTeam } from './teamsEdit'

const doc: TeamsDoc = {
  version: 1,
  rev: 3,
  teams: [
    { id: 'a', name: 'Docs', members: ['one', 'two'] },
    { id: 'b', name: 'Release', members: ['three'] },
  ],
}

describe('counting what was changed', () => {
  it('counts a bot that moved once, and not one put back', () => {
    expect(countChanges(doc, moveBot(doc, 'one', 'b'))).toBe(1)
    expect(countChanges(doc, moveBot(moveBot(doc, 'one', 'b'), 'one', 'a'))).toBe(0)
  })

  it('counts the bots of a deleted team with the team', () => {
    expect(countChanges(doc, removeTeam(doc, 'a'))).toBe(1)
  })
})
