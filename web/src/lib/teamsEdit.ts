/**
 * Edits of the teams document. Each returns the whole new one, with the `rev`
 * it was made from, and leaves its input alone.
 */
import type { TeamsDoc } from '@/api/types'

/** The team a bot is in, or `null`. */
export const teamOf = (doc: TeamsDoc, bot: string): string | null =>
  doc.teams.find((t) => t.members.includes(bot))?.id ?? null

/** Puts `bot` in one team, or in none. */
export function moveBot(doc: TeamsDoc, bot: string, teamId: string | null): TeamsDoc {
  return {
    ...doc,
    teams: doc.teams.map((team) => {
      if (team.id === teamId) return team.members.includes(bot) ? team : { ...team, members: [...team.members, bot] }
      return { ...team, members: team.members.filter((name) => name !== bot) }
    }),
  }
}

/** A new team with no name and no bots, last in the list. */
export const addEmptyTeam = (doc: TeamsDoc, id: string): TeamsDoc => ({
  ...doc,
  teams: [...doc.teams, { id, name: '', members: [] }],
})

/** Its bots are then in no team. */
export const removeTeam = (doc: TeamsDoc, id: string): TeamsDoc => ({ ...doc, teams: doc.teams.filter((t) => t.id !== id) })

export const trimNames = (doc: TeamsDoc): TeamsDoc => ({
  ...doc,
  teams: doc.teams.map((t) => ({ ...t, name: t.name.trim() })),
})

/**
 * How many things were changed: each new, deleted or renamed team, and each bot
 * that is now elsewhere. The bots of a deleted team count with the team.
 */
export function countChanges(base: TeamsDoc, draft: TeamsDoc): number {
  const kept = new Set(draft.teams.map((t) => t.id))
  let count = base.teams.filter((t) => !kept.has(t.id)).length
  for (const team of draft.teams) {
    const before = base.teams.find((t) => t.id === team.id)
    if (!before || before.name.trim() !== team.name.trim()) count++
  }
  for (const bot of new Set([...base.teams, ...draft.teams].flatMap((t) => t.members))) {
    const was = teamOf(base, bot)
    if (was !== null && !kept.has(was)) continue
    if (was !== teamOf(draft, bot)) count++
  }
  return count
}

const MAX_NAME_CHARS = 60

/** A problem with each team's name, by team id. zuisd has the last word. */
export function teamErrors(doc: TeamsDoc): Map<string, string> {
  const errors = new Map<string, string>()
  for (const team of doc.teams) {
    const name = team.name.trim().toLowerCase()
    if (!name) errors.set(team.id, 'Enter a team name.')
    else if ([...name].length > MAX_NAME_CHARS) errors.set(team.id, `Team names are at most ${MAX_NAME_CHARS} characters.`)
    else if (doc.teams.some((t) => t.id !== team.id && t.name.trim().toLowerCase() === name)) {
      errors.set(team.id, `A team named “${team.name.trim()}” already exists.`)
    }
  }
  return errors
}

/** `randomUUID` needs a secure context; this works on plain HTTP too. */
export function newTeamId(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (x) => x.toString(16).padStart(2, '0')).join('')
}
