import type { TeamsDoc } from '@/api/pending'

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

const MAX_NAME_CHARS = 60

/** A problem with each team's name, by team id. */
export function teamErrors(doc: TeamsDoc): Map<string, string> {
  const errors = new Map<string, string>()
  for (const team of doc.teams) {
    const name = team.name.trim().toLowerCase()
    if (!name) errors.set(team.id, 'Enter a team name.')
    else if ([...name].length > MAX_NAME_CHARS) errors.set(team.id, `At most ${MAX_NAME_CHARS} characters.`)
    else if (doc.teams.some((t) => t.id !== team.id && t.name.trim().toLowerCase() === name)) {
      errors.set(team.id, 'Another team has this name.')
    }
  }
  return errors
}

export const trimNames = (doc: TeamsDoc): TeamsDoc => ({
  ...doc,
  teams: doc.teams.map((t) => ({ ...t, name: t.name.trim() })),
})

/** `randomUUID` needs a secure context; this works on plain HTTP too. */
export function newTeamId(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (x) => x.toString(16).padStart(2, '0')).join('')
}
